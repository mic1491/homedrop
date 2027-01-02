/* HomeDrop 前端：無框架、無相依，一個檔案 */
'use strict';

const $ = (s, el = document) => el.querySelector(s);
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

const S = {
  me: null,
  tab: 'files',
  path: [],          // ['分享名', '子資料夾', ...]
  entries: [],
  canUpload: false,
  canWrite: false,
  sort: localStorage.hdSort || 'name',
  layout: localStorage.hdLayout || 'list',
  search: '',
  selecting: false,
  selected: new Set(),
  shares: [],
};

// ───────── 圖示 ─────────
const I = {
  folder: '<svg viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" class="fill"/></svg>',
  image: '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><circle cx="9" cy="10" r="2"/><path d="m21 16-5-5-9 9"/></svg>',
  video: '<svg viewBox="0 0 24 24"><rect x="2" y="5" width="14" height="14" rx="3"/><path d="m16 10 6-3v10l-6-3"/></svg>',
  audio: '<svg viewBox="0 0 24 24"><path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/></svg>',
  pdf: '<svg viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5M9 13h6M9 17h4"/></svg>',
  doc: '<svg viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5M9 12h6M9 15h6M9 18h4"/></svg>',
  sheet: '<svg viewBox="0 0 24 24"><rect x="4" y="3" width="16" height="18" rx="2"/><path d="M4 9h16M4 15h16M10 3v18"/></svg>',
  slide: '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M12 16v4M8 20h8"/></svg>',
  disc: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/></svg>',
  zip: '<svg viewBox="0 0 24 24"><rect x="4" y="3" width="16" height="18" rx="2"/><path d="M12 3v2M12 7v2M12 11v2M10 15h4v3h-4z"/></svg>',
  code: '<svg viewBox="0 0 24 24"><path d="m8 7-5 5 5 5M16 7l5 5-5 5M14 4l-4 16"/></svg>',
  app: '<svg viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="4"/><path d="M9 12h6M12 9v6"/></svg>',
  file: '<svg viewBox="0 0 24 24"><path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8z"/><path d="M14 3v5h5"/></svg>',
  share: '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M3 9h18"/></svg>',
  chev: '<svg class="chev" viewBox="0 0 8 14"><path d="m1 1 6 6-6 6"/></svg>',
  more: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><circle cx="7.5" cy="12" r=".6" class="fill"/><circle cx="12" cy="12" r=".6" class="fill"/><circle cx="16.5" cy="12" r=".6" class="fill"/></svg>',
  plus: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><path d="M12 8v8M8 12h8"/></svg>',
  sort: '<svg viewBox="0 0 24 24"><path d="M7 4v16M3 16l4 4 4-4M17 20V4M13 8l4-4 4 4"/></svg>',
  grid: '<svg viewBox="0 0 24 24"><rect x="3" y="3" width="7" height="7" rx="1.5"/><rect x="14" y="3" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/></svg>',
  list: '<svg viewBox="0 0 24 24"><path d="M8 6h13M8 12h13M8 18h13"/><circle cx="3.5" cy="6" r="1" class="fill"/><circle cx="3.5" cy="12" r="1" class="fill"/><circle cx="3.5" cy="18" r="1" class="fill"/></svg>',
  download: '<svg viewBox="0 0 24 24"><path d="M12 4v12M7 11l5 5 5-5M5 20h14"/></svg>',
  inbox: '<svg viewBox="0 0 24 24"><path d="M4 13l2.5-7h11l2.5 7v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1z"/><path d="M4 13h4.5l1.5 2.5h4l1.5-2.5H20"/></svg>',
  trash: '<svg viewBox="0 0 24 24"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 12a2 2 0 0 0 2 2h6a2 2 0 0 0 2-2l1-12M9 7V4h6v3"/></svg>',
  pencil: '<svg viewBox="0 0 24 24"><path d="M4 20h4L19 9l-4-4L4 16z"/><path d="m14 6 4 4"/></svg>',
  airdrop: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="2"/><path d="M8.5 15.5a5 5 0 1 1 7 0M5.6 18.4a9 9 0 1 1 12.8 0"/></svg>',
  shareOut: '<svg viewBox="0 0 24 24"><path d="M12 3v13M7 8l5-5 5 5M5 12v7a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-7"/></svg>',
  finder: '<svg viewBox="0 0 24 24"><rect x="3" y="3" width="18" height="18" rx="4"/><path d="M12 3c-2 4-2 10 0 18M8 9v1M16 9v1M8 15c2.5 2 5.5 2 8 0"/></svg>',
  newFolder: '<svg viewBox="0 0 24 24"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/><path d="M12 10v6M9 13h6"/></svg>',
  upload: '<svg viewBox="0 0 24 24"><path d="M12 16V4M7 9l5-5 5 5M5 20h14"/></svg>',
  wifi: '<svg viewBox="0 0 24 24"><path d="M2 9a15 15 0 0 1 20 0M5.5 12.5a10 10 0 0 1 13 0M9 16a5 5 0 0 1 6 0"/><circle cx="12" cy="19" r="1.2" class="fill"/></svg>',
  copy: '<svg viewBox="0 0 24 24"><rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 8V5a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h3"/></svg>',
  user: '<svg viewBox="0 0 24 24"><circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/></svg>',
  users: '<svg viewBox="0 0 24 24"><circle cx="9" cy="8" r="3.5"/><path d="M2 20a7 7 0 0 1 14 0M16 4a3.5 3.5 0 0 1 0 7M22 20a7 7 0 0 0-4-6.3"/></svg>',
  power: '<svg viewBox="0 0 24 24"><path d="M12 3v9M6.3 6.3a8 8 0 1 0 11.4 0"/></svg>',
  lock: '<svg viewBox="0 0 24 24"><rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/></svg>',
  eye: '<svg viewBox="0 0 24 24"><path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/></svg>',
  tag: '<svg viewBox="0 0 24 24"><path d="M3 12V4h8l10 10-8 8z"/><circle cx="7.5" cy="8.5" r="1.3" class="fill"/></svg>',
  mac: '<svg viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M2 20h20"/></svg>',
  win: '<svg viewBox="0 0 24 24"><path d="M3 5.5 10 4.5v7H3zM12 4.2 21 3v8.5h-9zM3 12.5h7v7l-7-1zM12 12.5h9V21l-9-1.2z" class="fill"/></svg>',
  phone: '<svg viewBox="0 0 24 24"><rect x="6" y="2" width="12" height="20" rx="3"/><path d="M11 18h2"/></svg>',
  sync: '<svg viewBox="0 0 24 24"><path d="M20 11a8 8 0 0 0-14.3-4.9L4 8M4 3v5h5M4 13a8 8 0 0 0 14.3 4.9L20 16M20 21v-5h-5"/></svg>',
  drive: '<svg viewBox="0 0 24 24"><rect x="3" y="13" width="18" height="7" rx="2"/><path d="M5 13l2.5-8h9L19 13M7 16.5h.01"/></svg>',
  play: '<svg viewBox="0 0 24 24"><path d="M8 5.5v13l11-6.5z"/></svg>',
  zoom: '<svg viewBox="0 0 24 24"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5L21 21M10.5 7.5v6M7.5 10.5h6"/></svg>',
  rotL: '<svg viewBox="0 0 24 24"><path d="M4 4v5h5"/><path d="M4.6 9A8 8 0 1 1 6 17.5"/></svg>',
  rotR: '<svg viewBox="0 0 24 24"><path d="M20 4v5h-5"/><path d="M19.4 9A8 8 0 1 0 18 17.5"/></svg>',
  qr: '<svg viewBox="0 0 24 24"><path d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h2v2h-2zM18 14h2v2h-2zM14 18h2v2h-2zM18 18h2v2h-2z"/></svg>',
  star: '<svg viewBox="0 0 24 24"><path d="M12 3.5l2.6 5.3 5.8.8-4.2 4.1 1 5.8-5.2-2.7-5.2 2.7 1-5.8-4.2-4.1 5.8-.8z"/></svg>',
  clock: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/></svg>',
  laptop: '<svg viewBox="0 0 24 24"><rect x="4" y="5" width="16" height="11" rx="1.5"/><path d="M2 19h20"/></svg>',
  globe: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/></svg>',
  logout: '<svg viewBox="0 0 24 24"><path d="M15 4h3a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-3M10 17l-5-5 5-5M5 12h11"/></svg>',
  emptyBox: '<svg viewBox="0 0 64 64"><path d="M8 24 32 12l24 12v24L32 60 8 48z"/><path d="m8 24 24 12 24-12M32 36v24"/></svg>',
  back: '<svg viewBox="0 0 12 20"><path d="M10 2 2 10l8 8"/></svg>',
  fwd: '<svg viewBox="0 0 12 20"><path d="m2 2 8 8-8 8"/></svg>',
  select: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10"/><path d="m8 12 3 3 5-6"/></svg>',
};

const KINDS = {
  image: 'jpg jpeg png gif webp heic heif bmp svg avif tif tiff dng cr2 cr3 nef arw raf orf rw2',
  video: 'mp4 mov m4v webm mkv avi wmv flv 3gp mts m2ts',
  audio: 'mp3 m4a aac wav flac ogg opus wma aiff',
  pdf: 'pdf',
  doc: 'doc docx pages rtf txt md odt',
  sheet: 'xls xlsx numbers csv ods',
  slide: 'ppt pptx key odp',
  zip: 'zip rar 7z tar gz tgz bz2 xz dmg iso',
  code: 'js ts json html css py rs go java c cpp h sh rb php swift kt yml yaml toml xml sql',
  app: 'exe msi app apk ipa pkg deb',
};
const EXT2KIND = {};
for (const [k, v] of Object.entries(KINDS)) v.split(' ').forEach((e) => (EXT2KIND[e] = k));
const ext = (n) => (n.includes('.') ? n.split('.').pop().toLowerCase() : '');
const kindOf = (e) => (e.dir ? 'folder' : EXT2KIND[ext(e.name)] || 'file');
const WEB_IMG = new Set('jpg jpeg png gif webp svg avif bmp'.split(' '));
const MEDIA = new Set('jpg jpeg png gif webp heic heif avif tif tiff bmp dng cr2 cr3 nef arw raf orf rw2 mp4 mov m4v 3gp mkv webm avi mts m2ts'.split(' '));
const isMediaName = (n) => MEDIA.has(ext(n));
const isVideoName = (n) => KINDS.video.split(' ').includes(ext(n)) || ['mts', 'm2ts'].includes(ext(n));
const canThumb = (e) => !e.dir && isMediaName(e.name);
const thumbUrl = (parts, v) => '/t/' + parts.map(encodeURIComponent).join('/') + (v ? '?v=' + v : '');
const isSafari = () => /^((?!chrome|android).)*safari/i.test(navigator.userAgent);
const isMobile = () => matchMedia('(pointer: coarse)').matches;

function fmtSize(b) {
  if (b < 1024) return b + ' B';
  const u = ['KB', 'MB', 'GB', 'TB'];
  let i = -1;
  do { b /= 1024; i++; } while (b >= 1024 && i < u.length - 1);
  return (b >= 100 ? b.toFixed(0) : b.toFixed(1)) + ' ' + u[i];
}
function fmtDate(s) {
  if (!s) return '';
  const d = new Date(s * 1000), now = new Date();
  const hm = d.toLocaleTimeString(HDI18N.lang, { hour: '2-digit', minute: '2-digit', hour12: false });
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = (day(now) - day(d)) / 864e5;
  if (diff === 0) return (""+HDI18N.t("今天")+" ") + hm;
  if (diff === 1) return (""+HDI18N.t("昨天")+" ") + hm;
  if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString(HDI18N.lang, {month:'short',day:'numeric'});
  return d.toLocaleDateString(HDI18N.lang, {year:'numeric',month:'numeric',day:'numeric'});
}
const vpath = (parts) => '/' + parts.join('/');
const fileUrl = (parts, dl) => '/f/' + parts.map(encodeURIComponent).join('/') + (dl ? '?dl=1' : '');

// ───────── API ─────────
async function api(method, url, body) {
  const opt = { method, headers: { 'x-hd': '1' } };
  if (body !== undefined) {
    opt.headers['content-type'] = 'application/json';
    opt.body = JSON.stringify(body);
  }
  let r;
  try {
    r = await fetch(url, opt);
  } catch (e) {
    goOffline();
    const err = new Error((""+HDI18N.t("無法連線到伺服器")+""));
    err.offline = true;
    throw err;
  }
  let data = null;
  try { data = await r.json(); } catch { /* 非 JSON */ }
  if (!r.ok) {
    const err = new Error((data && data.error) || `${HDI18N.t("錯誤")} ${r.status}`);
    err.status = r.status;
    throw err;
  }
  return data;
}

let toastTimer;
function toast(msg, isErr) {
  const t = $('#toast');
  t.textContent = msg;
  t.className = 'toast on' + (isErr ? ' err' : '');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.className = 'toast' + (isErr ? ' err' : '')), 2600);
}
// ── 斷線偵測：連不上時顯示橫幅，每 3 秒試一次，恢復後自動重新整理畫面 ──
let offline = false;
function goOffline() {
  if (offline) return;
  offline = true;
  $('#offline').hidden = false;
  (async function poll() {
    while (offline) {
      await waitRetry(3000);
      try {
        const r = await fetchT('/api/ping', { cache: 'no-store' }, 5000);
        if (r.ok) {
          offline = false;
          $('#offline').hidden = true;
          toast((""+HDI18N.t("已重新連線")+""));
          await loadMe().catch(() => {});
          if (!S.selecting && !document.querySelector('.viewer') && !$('#sheet').classList.contains('on')) route();
        }
      } catch { /* 繼續等 */ }
    }
  })();
}
addEventListener('offline', goOffline);
// 從背景切回來（手機鎖屏後）時確認一下連線
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible' && !offline) fetchT('/api/ping', { cache: 'no-store' }, 5000).catch(goOffline);
});

const fail = (e) => {
  if (e.offline) return; // 橫幅已經在提示了
  if (e.status === 401) return showLogin();
  toast(e.message || String(e), true);
};

// ───────── 面板 ─────────
let sheetClose = null;
function openSheet(html, cls = '') {
  const sh = $('#sheet');
  sh.className = 'sheet ' + cls;
  sh.innerHTML = html;
  requestAnimationFrame(() => {
    sh.classList.add('on');
    $('#backdrop').classList.add('on');
  });
  return sh;
}
function closeSheet() {
  $('#sheet').classList.remove('on');
  $('#backdrop').classList.remove('on');
  if (sheetClose) { const f = sheetClose; sheetClose = null; f(); }
}
$('#backdrop').onclick = closeSheet;

/** iOS action sheet。actions: [{label, icon, danger, run}] */
function actionSheet(title, actions) {
  const sh = openSheet(
    `<div class="acts">${title ? `<div class="head">${esc(title)}</div>` : ''}${actions
      .map((a, i) => `<button data-i="${i}" class="${a.danger ? 'danger' : ''}">${a.icon || ''}${esc(a.label)}</button>`)
      .join('')}</div><button class="cancel">${HDI18N.h("取消")}</button>`
  );
  sh.querySelectorAll('.acts button').forEach((b) => (b.onclick = () => { closeSheet(); actions[+b.dataset.i].run(); }));
  $('.cancel', sh).onclick = closeSheet;
}

/** 表單面板：body 是 HTML，onSave(sheetEl) 回傳 Promise；丟錯就留在畫面 */
function formSheet(title, body, onSave, saveLabel = (""+HDI18N.t("完成")+"")) {
  const sh = openSheet(
    `<div class="grabber"></div><div class="form-head"><button class="x">${HDI18N.h("取消")}</button><b>${esc(title)}</b><button class="ok">${esc(saveLabel)}</button></div><div class="form-body">${body}</div>`,
    'form'
  );
  $('.x', sh).onclick = closeSheet;
  const ok = $('.ok', sh);
  const submit = async () => {
    ok.disabled = true;
    try { await onSave(sh); closeSheet(); } catch (e) { fail(e); } finally { ok.disabled = false; }
  };
  ok.onclick = submit;
  sh.querySelectorAll('input').forEach((i) => i.addEventListener('keydown', (e) => e.key === 'Enter' && submit()));
  const first = sh.querySelector('input');
  if (first && !isMobile()) setTimeout(() => first.focus(), 300);
  return sh;
}

function prompt2(title, label, value, onOk) {
  formSheet(
    title,
    `<div class="group" style="margin-top:8px"><div class="row"><input class="left" id="pv" value="${esc(value || '')}" placeholder="${esc(label)}" autocapitalize="off" autocorrect="off"></div></div>`,
    (sh) => onOk($('#pv', sh).value.trim())
  );
  const i = $('#sheet #pv');
  setTimeout(() => {
    i.focus();
    const dot = i.value.lastIndexOf('.');
    i.setSelectionRange(0, dot > 0 ? dot : i.value.length);
  }, 320);
}

function confirmSheet(title, label, run) {
  actionSheet(title, [{ label, danger: true, run }]);
}

const sw = (id, on, disabled) => `<label class="switch"><input type="checkbox" id="${id}" ${on ? 'checked' : ''} ${disabled ? 'disabled' : ''}><i></i></label>`;

// ───────── 導覽 ─────────
function setNav({ title, back, actions = [], search = false }) {
  $('#title').textContent = title;
  $('#miniTitle').textContent = title;
  document.title = title === 'HomeDrop' ? 'HomeDrop' : `${title} · HomeDrop`;
  const bb = $('#backBtn');
  bb.hidden = !back;
  if (back) { $('#backLabel').textContent = back.label; bb.onclick = back.run; }
  const na = $('#navActions');
  na.innerHTML = '';
  for (const a of actions) {
    const b = document.createElement('button');
    b.innerHTML = a.icon || esc(a.label);
    if (a.label && a.icon) b.title = a.label;
    if (a.bold) b.style.fontWeight = '600';
    b.onclick = a.run;
    na.appendChild(b);
  }
  $('#searchWrap').hidden = !search;
}
addEventListener('scroll', () => $('#nav').classList.toggle('scrolled', scrollY > 40), { passive: true });

document.querySelectorAll('.tabbar button').forEach((b) => (b.onclick = () => go(b.dataset.tab === 'files' ? '#/files' : b.dataset.tab === 'photos' ? '#/photos/' + (S.photoPath || []).map(encodeURIComponent).join('/') : '#/' + b.dataset.tab)));

function go(hash) {
  if (location.hash === hash) route(); else location.hash = hash;
}
addEventListener('hashchange', route);

function route() {
  $('#cloudPreviewDialog')?.close();
  clearInterval(Cloud.backupTimer);
  const h = decodeURIComponent(location.hash.slice(1) || '/files');
  const [, tab, ...rest] = h.split('/');
  S.tab = tab === 'cloud' ? 'cloud' : tab === 'backup' ? 'photos' : ['files', 'photos', 'connect', 'settings'].includes(tab) ? tab : 'files';
  if(S.tab==='cloud')Cloud.mode=rest[0]==='photos'?'photos':'files';
  document.querySelectorAll('.tabbar button').forEach((b) => b.classList.toggle('active', b.dataset.tab === (S.tab === 'cloud' ? Cloud.mode : S.tab)));
  exitSelect(false);
  clearInterval(devicesTimer);
  scrollTo(0, 0);
  if (S.tab === 'cloud') { renderCloud(); }
  else if (S.tab === 'files') {
    const np = rest.filter(Boolean);
    if (np.join('/') !== S.path.join('/')) S.search = '';
    S.path = np;
    $('#search').value = S.search;
    renderFiles();
  } else if (tab === 'backup') renderWebBackup();
  else if (S.tab === 'photos') renderPhotos(rest.filter(Boolean));
  else if (S.tab === 'connect') renderConnect();
  else if (rest[0] === 'devices') renderDevices();
  else if (rest[0] === 'activity') renderActivity();
  else if (rest[0] === 'trash') renderTrash();
  else if (rest[0] === 'storage') renderStorage();
  else if (rest[0] === 'diag') renderDiag();
  else if (rest[0] === 'media') renderMedia();
  else if (rest[0] === 'smb') renderSmb();
  else if (rest[0] === 'puff') renderPuff();
  else if (rest[0] === 'links') renderLinks();
  else if (rest[0] === 'sync') renderSync();
  else if (rest[0] === 'drives') renderDrives();
  else if (rest[0] === 'backup') renderBackup();
  else if (rest[0] === 'help') renderHelp();
  else renderSettings();
}

const view = () => $('#view');
const goPath = (parts) => go('#/files/' + parts.map(encodeURIComponent).join('/'));

// ───────── 我的最愛、最近使用 ─────────
// 登入的帳號存在伺服器（換裝置也看得到）；訪客存在這個瀏覽器
const Prefs = {
  fav: [], recent: [], loaded: false,
  local() { return !S.me?.signed_in; },
  async load() {
    try {
      if (this.local()) {
        const d = JSON.parse(localStorage.hd_prefs_guest || '{}');
        this.fav = (d.favorites || []).map((x) => ({ ...x, ok: true, name: x.path.split('/').pop() }));
        this.recent = (d.recent || []).map((x) => ({ ...x, ok: true, name: x.path.split('/').pop() }));
      } else {
        const d = await api('GET', '/api/me/prefs');
        this.fav = d.favorites; this.recent = d.recent;
      }
    } catch { this.fav = []; this.recent = []; }
    this.loaded = true;
  },
  saveLocal() { localStorage.hd_prefs_guest = JSON.stringify({ favorites: this.fav.map(({ path, dir, t }) => ({ path, dir, t })), recent: this.recent.slice(0, 30).map(({ path, dir, t }) => ({ path, dir, t })) }); },
  isFav(path) { return this.fav.some((f) => f.path === path); },
  async toggle(path, dir) {
    const on = !this.isFav(path);
    if (this.local()) {
      this.fav = this.fav.filter((f) => f.path !== path);
      if (on) this.fav.push({ path, dir, t: Date.now() / 1000 | 0, ok: true, name: path.split('/').pop() });
      this.saveLocal();
    } else {
      await api('POST', '/api/me/fav', { path, dir, on });
      await this.load();
    }
    toast(on ? (""+HDI18N.t("已加入我的最愛")+"") : (""+HDI18N.t("已從我的最愛移除")+""));
  },
  add(path, dir = false) {
    const item = { path, dir, t: Date.now() / 1000 | 0, ok: true, name: path.split('/').pop() };
    this.recent = [item, ...this.recent.filter((r) => r.path !== path)].slice(0, 30);
    if (this.local()) this.saveLocal();
    else api('POST', '/api/me/recent', { path, dir }).catch(() => {});
  },
  async clearRecent() {
    this.recent = [];
    if (this.local()) this.saveLocal();
    else await api('POST', '/api/me/recent/clear', {});
  },
};

/** 打開最愛或最近使用的項目 */
function openPref(it) {
  if (!it.ok) return toast('這個項目已經不在了（被搬走、改名或刪除）');
  const parts = it.path.split('/').filter(Boolean);
  if (it.dir) return goPath(parts);
  S.openAfter = parts.pop();
  goPath(parts);
}

function prefRows(items, kind) {
  return items.map((it, i) => {
    const k = kindOf({ name: it.name, dir: it.dir });
    const where = it.path.split('/').filter(Boolean).slice(0, -1).join(' › ');
    return `<button class="row has-icon" data-${kind}="${i}" style="${it.ok ? '' : 'opacity:.45'}"><span class="ic ic-${k}">${I[k]}</span><div class="grow"><div class="name">${esc(it.name)}</div><div class="sub">${it.ok ? esc(where) || (""+HDI18N.t("分享資料夾")+"") : '已經不在了'}${kind === 'rc' ? '・' + ago(Math.floor(Date.now() / 1000) - it.t) : ''}</div></div>${I.chev}</button>`;
  }).join('');
}

// ───────── 登入 ─────────
function showLogin() {
  setNav({ title: (""+HDI18N.t("登入")+"") });
  $('#tabbar').hidden = true;
  view().innerHTML = `
    <div class="login">
      <img src="/icon.svg" alt="">
      <h2>${esc(S.me?.server_name || 'HomeDrop')}</h2>
      <p>${HDI18N.h("登入以存取檔案")}</p>
      <div class="group">
        <div class="row has-icon"><span class="ic ic-blue">${I.user}</span><input id="lu" placeholder="${HDI18N.h("帳號")}" autocapitalize="off" autocorrect="off" autocomplete="username"></div>
        <div class="row has-icon"><span class="ic ic-gray">${I.lock}</span><input id="lp" type="password" placeholder="${HDI18N.h("密碼")}" autocomplete="current-password"></div>
      </div>
      <button class="btn" id="lb">${HDI18N.h("登入")}</button>
      ${S.me?.guest_enabled ? ("<p style=\"margin-top:16px\"><button class=\"link\" id=\"lg\">"+HDI18N.h("以訪客身分瀏覽")+"</button></p>") : ''}
      <p style="margin-top:40px;font-size:13px">${about()}</p>
    </div>`;
  const submit = async () => {
    try {
      await api('POST', '/api/login', { name: $('#lu').value.trim(), pass: $('#lp').value });
      await loadMe();
      $('#tabbar').hidden = false;
      toast((""+HDI18N.t("歡迎回來")+""));
      route();
    } catch (e) { toast(e.message, true); $('#lp').select(); }
  };
  $('#lb').onclick = submit;
  $('#lp').onkeydown = (e) => e.key === 'Enter' && submit();
  $('#lu').onkeydown = (e) => e.key === 'Enter' && $('#lp').focus();
  const lg = $('#lg');
  if (lg) lg.onclick = () => { $('#tabbar').hidden = false; route(); };
  if (!isMobile()) $('#lu').focus();
}

async function loadMe() {
  S.me = await api('GET', '/api/me');
  Prefs.load();
  return S.me;
}

// ───────── 檔案 ─────────
function sortEntries(list) {
  const by = S.sort;
  const coll = new Intl.Collator(HDI18N.lang, { numeric: true, sensitivity: 'base' });
  return [...list].sort((a, b) => {
    if (a.dir !== b.dir) return a.dir ? -1 : 1;
    if (by === 'date') return b.mtime - a.mtime;
    if (by === 'size') return b.size - a.size;
    if (by === 'kind') return coll.compare(ext(a.name), ext(b.name)) || coll.compare(a.name, b.name);
    return coll.compare(a.name, b.name);
  });
}

function visibleEntries() {
  const q = S.search.trim().toLowerCase();
  return sortEntries(q ? S.entries.filter((e) => e.name.toLowerCase().includes(q)) : S.entries);
}


// ── 雲端儲存空間（v0.13.0 原生 API / 本機掛載，電腦管理員專用） ──
const Cloud = { provider:'google', trail:[], files:[], page:'', busy:false, seq:0, authUrl:'', layout:'grid', mode:'files', backupTimer:0 };
const cloudBase = '/api/admin/cloud';
const cloudHere = () => location.hash.startsWith('#/cloud');
const cloudParent = () => Cloud.trail.at(-1)?.id || '';
const cloudQuery = (data) => new URLSearchParams(data).toString();
function cloudLink(id) { return /^[A-Za-z0-9_-]{1,256}$/.test(id) ? 'https://drive.google.com/open?id=' + encodeURIComponent(id) : null; }
function cloudReset() { $('#cloudPreviewDialog')?.close(); Cloud.trail=[]; Cloud.files=[]; Cloud.page=''; }
async function renderCloud() {
  const seq=++Cloud.seq;
  clearInterval(Cloud.backupTimer);
  const album=Cloud.mode==='photos';
  setNav({title:album?(""+HDI18N.t("雲端與磁碟相簿")+""):(""+HDI18N.t("雲端與磁碟")+""),back:{label:album?(""+HDI18N.t("相簿")+""):(""+HDI18N.t("檔案")+""),run:()=>go(album?'#/photos':'#/files')}});
  if (!S.me?.local || !S.me?.admin) {
    view().innerHTML=("<div class=\"empty\"><b>"+HDI18N.h("僅限電腦本機管理員")+"</b>"+HDI18N.h("雲端權限需由電腦端管理。")+"</div>");return;
  }
  view().innerHTML='<div class="spinner"></div>';
  let d;
  try { d=await api('GET',cloudBase); } catch(e) { if(cloudHere())view().innerHTML='<div class="empty">'+esc(e.message)+'</div>';return; }
  if(!cloudHere()||seq!==Cloud.seq)return;
  if(!d.pending)Cloud.authUrl='';
  const connected=Cloud.provider==='google'?d.connected:!!d.mount;
  view().innerHTML=`
    <div class="cloud-tabs" role="group" aria-label="${HDI18N.h("連線方式")}">
      <button id="cloudGoogle" aria-pressed="${Cloud.provider==='google'}">Google Drive API</button>
      <button id="cloudMount" aria-pressed="${Cloud.provider==='mount'}">${HDI18N.h("本機／外接硬碟")}</button>
    </div>
    ${Cloud.provider==='google' ?
      (d.connected ? `<div class="group"><div class="row has-icon"><span class="ic ic-green">${I.user}</span><div class="grow"><div class="name">${esc(d.email||'Google Drive')}</div><div class="sub">已連線・${d.remembered?(""+HDI18N.t("已記憶登入")+""):(""+HDI18N.t("本次執行期間有效")+"")}</div></div><button class="link" id="cloudDisconnect">${d.remembered?(""+HDI18N.t("中斷並忘記")+""):(""+HDI18N.t("中斷")+"")}</button></div></div>`
      : d.pending ? `<div class="group"><div class="row"><div class="grow">${d.remembered?(""+HDI18N.t("正在恢復 Google 登入")+""):(""+HDI18N.t("等待 Google 授權")+"")}<div class="sub">${d.remembered?(""+HDI18N.t("可能需要允許 macOS 鑰匙圈讀取。")+""):(""+HDI18N.t("請到系統瀏覽器完成登入，再回這裡。")+"")}${Cloud.authUrl?`<br><a class="link" href="${esc(Cloud.authUrl)}" target="_blank" rel="noopener noreferrer">${HDI18N.h("開啟 Google 授權頁面")}</a>`:''}</div></div><button class="link" id="cloudDisconnect">${HDI18N.h("取消")}</button></div></div>`
      : `<div class="group"><div class="cloud-connect"><h2>${HDI18N.h("連接 Google Drive")}</h2><p class="sub">${HDI18N.h("選擇你的 Google 帳號並授權，即可在 HomeDrop 上傳及管理檔案。")}</p>
      <form id="cloudLogin" autocomplete="off">${d.oauth_ready?'':`<p class="sub">${HDI18N.h("此安裝包未附 Google 登入憑證。可使用自己的桌面 OAuth 憑證，或選擇本機／外接硬碟。")}</p><label>OAuth Client ID<input id="cloudClientId" type="text" required autocomplete="off" placeholder="…apps.googleusercontent.com"></label><label>OAuth Client Secret<input id="cloudSecret" type="password" autocomplete="off"></label>`}
      ${d.remember_available&&!d.remembered?("<label class=\"cloud-backup-check\"><input type=\"checkbox\" id=\"cloudRemember\"> "+HDI18N.h("在這台 Mac 記住登入（使用系統鑰匙圈）")+"</label>"):''}
      <button class="btn" type="submit" ${d.remembered?'disabled':''}>${HDI18N.h("連接 Google Drive")}</button>${d.remembered?("<button class=\"btn gray\" type=\"button\" id=\"cloudDisconnect\">"+HDI18N.h("清除登入記憶")+"</button>"):''}</form></div></div>
      <div class="section-foot">${HDI18N.h("只讀寫 HomeDrop 建立或已授權給 HomeDrop 的檔案，可選擇記住登入，或在程式結束時清除授權。Google 可能要求重新登入。")}<br>${HDI18N.h("若需瀏覽完整 Google Drive，請用本機掛載。")}</div>`)
      : `<div class="group"><div class="row has-icon"><span class="ic ic-folder">${I.folder}</span><div class="grow"><div class="name">${d.mount?(""+HDI18N.t("已掛載資料夾")+""):(""+HDI18N.t("尚未選擇資料夾")+"")}</div><div class="sub">${esc(d.mount||(""+HDI18N.t("選擇本機資料夾、外接硬碟，或 Google Drive 桌面版 My Drive")+""))}</div></div><button class="link" id="cloudPick">${HDI18N.h("選擇")}</button>${d.mount?("<button class=\"link\" id=\"cloudUnmount\">"+HDI18N.h("卸除")+"</button>"):''}</div></div><div class="section-foot">${HDI18N.h("直接讀寫所選資料夾，不會複製相簿檔案或變更分享權限。若選擇 Google Drive 桌面版資料夾，同步由 Google Drive 負責。")}</div>`}
    ${d.error&&Cloud.provider==='google'?`<div class="section-foot" role="alert" style="color:var(--red)">${esc(d.error)}</div>`:''}
    ${connected?`<div class="cloud-tools"><div class="cloud-crumb"><button class="link" id="cloudRoot">${HDI18N.h("根目錄")}</button><span>${Cloud.trail.map(x=>esc(x.name)).join(' / ')}</span></div>
    <div class="cloud-buttons"><button class="btn gray" id="cloudNewFolder">${HDI18N.h("新增資料夾")}</button><button class="btn" id="cloudUpload">${HDI18N.h("上傳檔案")}</button></div></div>
    <div class="cloud-mode-switch" role="group" aria-label="${HDI18N.h("儲存來源檢視")}"><button id="cloudFileMode" aria-pressed="${!album}">${HDI18N.h("檔案")}</button><button id="cloudPhotoMode" aria-pressed="${album}">${HDI18N.h("相簿")}</button></div>
    <div class="cloud-view-switch" role="group" aria-label="${HDI18N.h("檔案顯示方式")}"><button id="cloudGrid" aria-pressed="${Cloud.layout==='grid'}">${HDI18N.h("縮圖")}</button><button id="cloudRows" aria-pressed="${Cloud.layout==='list'}">${HDI18N.h("列表")}</button></div>
    <input type="file" id="cloudFiles" multiple hidden><div id="cloudProgress" class="section-foot" role="status"></div><div id="cloudList"><div class="spinner"></div></div>${Cloud.provider==='google'&&S.me.pro?'<div id="cloudBackupCard"></div>':''}`:''}`;
  $('#cloudGoogle').onclick=()=>{if(Cloud.provider!=='google'){Cloud.provider='google';cloudReset();renderCloud()}};
  $('#cloudMount').onclick=()=>{if(Cloud.provider!=='mount'){Cloud.provider='mount';cloudReset();renderCloud()}};
  const login=$('#cloudLogin');
  if(login)login.onsubmit=async e=>{
    e.preventDefault();
    const btn=$('button',login);btn.disabled=true;
    try{
      const result=await api('POST',cloudBase+'/connect',d.oauth_ready?{remember:!!$('#cloudRemember')?.checked}:{client_id:$('#cloudClientId').value.trim(),client_secret:$('#cloudSecret').value});
      Cloud.authUrl=typeof result?.auth_url==='string'&&result.auth_url.startsWith('https://accounts.google.com/o/oauth2/v2/auth?')?result.auth_url:'';
      if($('#cloudSecret'))$('#cloudSecret').value='';toast((""+HDI18N.t("請在系統瀏覽器登入")+""));renderCloud();
    }catch(e){fail(e);btn.disabled=false;}
  };
  if(d.pending&&Cloud.provider==='google'){clearInterval(devicesTimer);devicesTimer=setInterval(()=>{if(cloudHere())renderCloud();else clearInterval(devicesTimer)},2000);}
  else clearInterval(devicesTimer);
  if($('#cloudDisconnect'))$('#cloudDisconnect').onclick=async()=>{try{await api('POST',cloudBase+'/disconnect');cloudReset();renderCloud();}catch(e){fail(e)}};
  if($('#cloudPick'))$('#cloudPick').onclick=async()=>{try{await api('POST',cloudBase+'/mount');cloudReset();renderCloud()}catch(e){fail(e)}};
  if($('#cloudUnmount'))$('#cloudUnmount').onclick=async()=>{try{await api('POST',cloudBase+'/unmount');cloudReset();renderCloud()}catch(e){fail(e)}};
  if(!connected)return;
  $('#cloudFileMode').onclick=()=>go('#/cloud');
  $('#cloudPhotoMode').onclick=()=>go('#/cloud/photos');
  $('#cloudRoot').onclick=()=>{cloudReset();renderCloud()};
  $('#cloudNewFolder').onclick=()=>prompt2((""+HDI18N.t("新增雲端資料夾")+""),(""+HDI18N.t("資料夾名稱")+""),'',async name=>{
    await api('POST',cloudBase+'/mkdir',{provider:Cloud.provider,parent:cloudParent(),name:name.trim()});renderCloud();
  });
  $('#cloudUpload').disabled=Cloud.busy;
  $('#cloudUpload').onclick=()=>$('#cloudFiles').click();
  $('#cloudFiles').onchange=e=>cloudUpload([...e.target.files]);
  $('#cloudGrid').onclick=()=>{Cloud.layout='grid';cloudRenderFiles(Cloud.provider)};
  $('#cloudRows').onclick=()=>{Cloud.layout='list';cloudRenderFiles(Cloud.provider)};
  if(Cloud.trail.length) {
    const btn=document.createElement('button');btn.className='link';btn.textContent=(""+HDI18N.t("返回上層")+"");
    btn.onclick=()=>{Cloud.trail.pop();renderCloud()};$('.cloud-crumb').prepend(btn);
  }
  await cloudList(false,seq);
  if($('#cloudBackupCard'))cloudBackupRefresh(seq);
}
async function cloudList(next,seq=Cloud.seq) {
  const parent=cloudParent(), provider=Cloud.provider;
  try {
    const d=await api('GET',cloudBase+'/list?'+cloudQuery({provider,parent,page:next?Cloud.page:''}));
    if(!cloudHere()||seq!==Cloud.seq||provider!==Cloud.provider||parent!==cloudParent())return;
    Cloud.files=next?Cloud.files.concat(d.files||[]):d.files||[];Cloud.page=d.nextPageToken||'';
    cloudRenderFiles(provider);
  } catch(e){if(cloudHere()&&seq===Cloud.seq&&$('#cloudList'))$('#cloudList').innerHTML=("<div class=\"empty\"><b>"+HDI18N.h("無法讀取檔案")+"</b>")+esc(e.message)+'</div>'}
}
function cloudIsPhoto(f) {
  return !f.dir && (/^image\/(jpeg|png|webp|gif|heic|heif|avif|tiff|bmp)$/i.test(f.mimeType||'') || /\.(jpe?g|jpe|png|webp|gif|heic|heif|avif|tiff?|bmp|dng|cr2|cr3|nef|arw|raf|orf|rw2)$/i.test(f.name));
}
function cloudIsVideo(f){return !f.dir&&(/^video\//i.test(f.mimeType||'')||/\.(mp4|mov|m4v|3gp|mkv|webm|avi|mts|m2ts)$/i.test(f.name));}
function cloudPreviewUrl(f,provider,large=false) {
  return cloudBase+'/preview?'+cloudQuery({provider,id:f.id,large:large?'true':'false'});
}
function cloudRenderFiles(provider) {
  const files=Cloud.mode==='photos'?Cloud.files.filter(f=>f.dir||cloudIsPhoto(f)||cloudIsVideo(f)):Cloud.files, list=$('#cloudList');if(!list)return;
  const grid=Cloud.layout==='grid';
  $('#cloudGrid')?.setAttribute('aria-pressed',String(grid));
  $('#cloudRows')?.setAttribute('aria-pressed',String(!grid));
  list.innerHTML=files.length?`<div class="${grid?'cloud-grid':'group'}">${files.map((f,i)=>{
    const k=cloudIsVideo(f)?'video':kindOf({name:f.name,dir:f.dir}), sub=f.dir?(""+HDI18N.t("資料夾")+""):f.size==null?'Google 文件':fmtSize(Number(f.size)||0);
    const photo=cloudIsPhoto(f);
    const icon=`<span class="ic ic-${photo?'image':k} cloud-thumb">${I[photo?'image':k]}${photo?`<img loading="lazy" decoding="async" src="${esc(cloudPreviewUrl(f,provider))}" alt="">`:''}</span>`;
    return `<div class="${grid?'cloud-tile':'row file'}">${grid?`<button class="cloud-tile-open" data-cloud-item="${i}" aria-label="${esc(f.name)}">${icon}<div class="name">${esc(f.name)}</div><div class="sub">${esc(sub)}</div></button>`:`${icon}<button class="grow cloud-file" data-cloud-item="${i}"><div class="name">${esc(f.name)}</div><div class="sub">${esc(sub)}</div></button>`}${f.dir?(grid?'':I.chev):`<button class="more" aria-label="檔案操作" data-cloud-more="${i}">${I.more}</button>`}</div>`;
  }).join('')}</div>`:(Cloud.mode==='photos'?("<div class=\"empty\"><b>"+HDI18N.h("這裡沒有照片或影片")+"</b>"+HDI18N.h("可以切換檔案檢視或載入更多。")+"</div>"):("<div class=\"empty\"><b>"+HDI18N.h("這裡沒有檔案")+"</b>"+HDI18N.h("可以新增資料夾或上傳檔案。")+"</div>"));
  list.querySelectorAll('.cloud-thumb img').forEach(img=>{img.onerror=()=>img.hidden=true; if(img.complete&&!img.naturalWidth)img.hidden=true;});
  if(Cloud.page){list.insertAdjacentHTML('beforeend',("<button class=\"btn gray\" id=\"cloudMore\">"+HDI18N.h("載入更多")+"</button>"));$('#cloudMore').onclick=()=>cloudList(true)}
  const open=f=>{if(f.dir){Cloud.trail.push({id:f.id,name:f.name});renderCloud()}else if(cloudIsPhoto(f))cloudPhotoViewer(f,provider);else cloudFileActions(f,provider)};
  list.querySelectorAll('[data-cloud-item]').forEach(b=>b.onclick=()=>open(files[Number(b.dataset.cloudItem)]));
  list.querySelectorAll('[data-cloud-more]').forEach(b=>b.onclick=()=>cloudFileActions(files[Number(b.dataset.cloudMore)],provider));
}
function cloudPhotoViewer(f,provider) {
  $('#cloudPreviewDialog')?.close();
  const photos=Cloud.files.filter(cloudIsPhoto);
  let index=photos.findIndex(x=>x.id===f.id);
  if(index<0)return;
  const dialog=document.createElement('dialog');dialog.id='cloudPreviewDialog';dialog.className='cloud-preview-dialog';
  dialog.setAttribute('aria-label',(""+HDI18N.t("照片預覽")+""));
  dialog.innerHTML=`<header><div class="cloud-preview-title"><strong></strong><small></small></div><button class="cloud-close" aria-label="${HDI18N.h("關閉預覽")}">✕</button></header><div class="cloud-preview-stage"><button class="cloud-prev" aria-label="${HDI18N.h("上一張")}">${I.back}</button><div class="cloud-preview-image"></div><button class="cloud-next" aria-label="${HDI18N.h("下一張")}">${I.fwd}</button></div><footer><button class="cloud-save">${I.download} ${HDI18N.h("下載原始檔")}</button></footer>`;
  document.body.appendChild(dialog);
  const draw=()=>{
    const photo=photos[index];$('.cloud-preview-title strong',dialog).textContent=photo.name;$('.cloud-preview-title small',dialog).textContent=(index+1)+' / '+photos.length;
    $('.cloud-prev',dialog).disabled=index===0;$('.cloud-next',dialog).disabled=index===photos.length-1;
    const holder=$('.cloud-preview-image',dialog);holder.innerHTML=("<div class=\"cloud-preview-state\">"+HDI18N.h("讀取照片中…")+"</div>");
    const img=new Image();img.alt=photo.name;img.decoding='async';
    img.onload=()=>{if(holder.contains(img))$('.cloud-preview-state',holder)?.remove()};
    img.onerror=()=>{if(holder.contains(img)){img.remove();const state=$('.cloud-preview-state',holder);if(state)state.textContent=(""+HDI18N.t("無法預覽這張照片，請下載原始檔。")+"")}};
    holder.appendChild(img);img.src=cloudPreviewUrl(photo,provider,true);
    $('.cloud-save',dialog).onclick=()=>cloudDownload(photo,provider);
  };
  const move=delta=>{if(index+delta>=0&&index+delta<photos.length){index+=delta;draw()}};
  $('.cloud-prev',dialog).onclick=()=>move(-1);$('.cloud-next',dialog).onclick=()=>move(1);
  $('.cloud-close',dialog).onclick=()=>dialog.close();
  dialog.addEventListener('keydown',e=>{if(e.key==='ArrowLeft'||e.key==='ArrowRight'){e.preventDefault();move(e.key==='ArrowLeft'?-1:1)}});
  dialog.addEventListener('close',()=>dialog.remove(),{once:true});
  draw();dialog.showModal();
}
function cloudDownload(f,provider){
  const a=document.createElement('a');a.href=cloudBase+'/download?'+cloudQuery({provider,id:f.id});a.download=f.name;document.body.appendChild(a);a.click();a.remove();
}

function cloudFileActions(f,provider){
  const link=provider==='google'?cloudLink(f.id):null;
  const nativeDoc=provider==='google'&&String(f.mimeType||'').startsWith('application/vnd.google-apps.');
  const actions=[];
  if(cloudIsPhoto(f))actions.push({label:(""+HDI18N.t("預覽照片")+""),icon:I.eye,run:()=>cloudPhotoViewer(f,provider)});
  if(!nativeDoc)actions.push({label:(""+HDI18N.t("下載檔案")+""),icon:I.download,run:()=>cloudDownload(f,provider)});
  if(link){actions.push({label:(""+HDI18N.t("在 Google Drive 開啟")+""),icon:I.shareOut,run:()=>window.open(link,'_blank','noopener')});actions.push({label:(""+HDI18N.t("複製原有連結（不變更分享權限）")+""),icon:I.copy,run:()=>navigator.clipboard.writeText(link).then(()=>toast((""+HDI18N.t("已複製連結")+""))).catch(fail)})}
  actionSheet(f.name,actions);
}
async function cloudUpload(files){
  if(Cloud.busy||!files.length)return;
  const provider=Cloud.provider,parent=cloudParent(),seq=Cloud.seq;
  Cloud.busy=true;
  if($('#cloudUpload'))$('#cloudUpload').disabled=true;
  let done=0,errors=[];
  for(const file of files){
    try{
      const progress=$('#cloudProgress');
      if(progress)progress.textContent=`${HDI18N.t("上傳")} ${done+errors.length+1}/${files.length}：${file.name}`;
      const r=await fetch(cloudBase+'/upload?'+cloudQuery({provider,parent,name:file.name}),{method:'PUT',headers:{'x-hd':'1','Content-Type':'application/octet-stream'},body:file});
      if(!r.ok){let d;try{d=await r.json()}catch{}throw new Error(d?.error||(""+HDI18N.t("上傳失敗")+" ")+r.status)}
      done++;
    }catch(e){errors.push(file.name+': '+e.message)}
  }
  Cloud.busy=false;
  toast(errors.length?`${HDI18N.t("完成")} ${done}，失敗 ${errors.length}`:`${HDI18N.t("已上傳")} ${done} 個檔案`,!!errors.length);
  if(cloudHere()&&seq===Cloud.seq){await cloudList(false,seq);if($('#cloudUpload'))$('#cloudUpload').disabled=false;if($('#cloudProgress'))$('#cloudProgress').textContent=errors.length?errors.join('；'):`${HDI18N.t("已上傳")} ${done} 個檔案`;}
  else if(cloudHere())renderCloud();
}

// Local administrator chooses a source and the currently viewed Drive folder.
// No uploads begin until the user explicitly starts the job.
async function cloudBackupRefresh(seq=Cloud.seq){
  const card=$('#cloudBackupCard');if(!card||!cloudHere())return;
  try{
    const d=await api('GET',cloudBase+'/backup');
    if(!cloudHere()||seq!==Cloud.seq||!document.body.contains(card))return;
    const j=d.job, active=j&&(j.enabled||j.running), destination=Cloud.trail.map(x=>x.name).join(' / ')||'Google Drive 根目錄';
    if(active){
      card.innerHTML=`<div class="section-title">${HDI18N.h("本機＋Google Drive 雙重備份")}</div><div class="group cloud-backup"><div class="name">${esc(j.share)} → Google Drive</div><div class="sub">${esc(j.account)} · ${esc(j.message)}</div><div class="cloud-backup-count">${HDI18N.h("新增")} ${j.uploaded} · 已略過 ${j.skipped} · 失敗 ${j.failed}</div><button class="btn gray" id="cloudBackupStop">${j.running?(""+HDI18N.t("停止後續備份")+""):(""+HDI18N.t("停止自動備份")+"")}</button></div>`;
      $('#cloudBackupStop').onclick=async()=>{try{await api('POST',cloudBase+'/backup/stop',{});cloudBackupRefresh(seq)}catch(e){fail(e)}};
      clearInterval(Cloud.backupTimer);Cloud.backupTimer=setInterval(()=>cloudBackupRefresh(seq),3000);return;
    }
    clearInterval(Cloud.backupTimer);
    card.innerHTML=`<div class="section-title">${HDI18N.h("本機＋Google Drive 雙重備份")}</div><div class="group cloud-backup"><div class="name">${HDI18N.h("備份本機相簿")}</div><p class="sub">${HDI18N.h("只複製指定分享中的照片與影片，保留本機原檔與資料夾結構。不會刪除或覆寫雲端檔案。")}</p>${j?`<div class="cloud-backup-count">${esc(j.message)} · 新增 ${j.uploaded} · 略過 ${j.skipped} · 失敗 ${j.failed}</div>`:''}
    <label>${HDI18N.h("來源分享")}<select id="cloudBackupSource">${(d.shares||[]).map(x=>`<option value="${esc(x)}">${esc(x)}</option>`).join('')}</select></label>
    <div class="sub">目的：${esc(destination)}（自動建立 HomeDrop 備份資料夾）</div><label class="cloud-backup-check"><input type="checkbox" id="cloudBackupAuto"> ${HDI18N.h("每 5 分鐘自動備份新照片（本次登入期間）")}</label>
    <button class="btn" id="cloudBackupStart" ${d.shares?.length?'':'disabled'}>${HDI18N.h("開始雙重備份")}</button>${d.shares?.length?'':("<div class=\"sub\">"+HDI18N.h("請先在設定新增本機或外接硬碟分享。")+"</div>")}</div>`;
    $('#cloudBackupStart').onclick=()=>{
      const share=$('#cloudBackupSource').value, automatic=$('#cloudBackupAuto').checked, parent=cloudParent();
      if(!share)return;
      confirmSheet('將「'+share+'」內的照片與影片複製到「'+destination+'」？'+(automatic?' 本次登入期間每 5 分鐘檢查新檔。':''),(""+HDI18N.t("開始備份")+""),async()=>{
        try{await api('POST',cloudBase+'/backup',{share,parent,automatic});cloudBackupRefresh(seq)}catch(e){fail(e)}
      });
    };
  }catch(e){if(document.body.contains(card))card.innerHTML='<div class="section-foot">'+esc(e.message)+'</div>'}
}
function openStorage(provider,mode){
  if(Cloud.provider!==provider){Cloud.provider=provider;cloudReset();}
  const hash=mode==='photos'?'#/cloud/photos':'#/cloud';
  if(location.hash===hash)renderCloud();else go(hash);
}
function storageSources(mode){
  if(!S.me.local||!S.me.admin)return '';
  return `<div class="section-title">${HDI18N.h("其他儲存來源")}</div><div class="group"><button class="row has-icon" data-storage="google"><span class="ic ic-blue">${I.drive}</span><div class="grow">Google Drive<div class="sub">${HDI18N.h("同一雲端資料夾")}</div></div>${I.chev}</button><button class="row has-icon" data-storage="mount"><span class="ic ic-purple">${I.folder}</span><div class="grow">${HDI18N.h("本機／外接硬碟")}<div class="sub">${HDI18N.h("選擇掛載資料夾")}</div></div>${I.chev}</button></div>`;
}
function bindStorageSources(mode){
  view().querySelectorAll('[data-storage]').forEach(b=>b.onclick=()=>openStorage(b.dataset.storage,mode));
}
async function renderFiles() {
  if (!S.me.signed_in && !S.me.guest) return showLogin();
  if (S.path.length === 0) return renderShares();
  const parts = S.path;
  const parent = parts.slice(0, -1);
  const title = parts[parts.length - 1];
  setNav({
    title,
    back: { label: parent.length ? parent[parent.length - 1] : (""+HDI18N.t("分享")+""), run: () => goPath(parent) },
    search: true,
    actions: [],
  });
  view().innerHTML = '<div class="spinner"></div>';
  try {
    const r = await api('GET', '/api/list?path=' + encodeURIComponent(vpath(parts)));
    if (S.path.join('/') !== parts.join('/')) return; // 使用者已經跳到別處
    S.entries = r.entries;
    S.canUpload = r.can_upload;
    S.canWrite = r.can_write;
    S.iso = r.iso;
  } catch (e) {
    if (e.status === 401) return showLogin();
    view().innerHTML = `<div class="empty">${I.emptyBox}<b>${HDI18N.h("無法開啟")}</b>${esc(e.message)}</div>`;
    return;
  }
  const actions = [];
  if (S.entries.length) actions.push({ icon: I.select, label: (""+HDI18N.t("選取")+""), run: enterSelect });
  actions.push({ icon: I.sort, label: (""+HDI18N.t("排序與顯示")+""), run: sortSheet });
  if (S.canUpload) actions.push({ icon: I.plus, label: (""+HDI18N.t("新增")+""), run: addSheet });
  if (S.iso) actions.push({ icon: I.disc, label: (""+HDI18N.t("ISO 選項")+""), run: () => isoSheet(parts[0]) });
  setNav({ title, back: { label: parent.length ? parent[parent.length - 1] : (""+HDI18N.t("分享")+""), run: () => goPath(parent) }, search: true, actions });
  drawEntries();
  if (S.openAfter) {
    const name = S.openAfter;
    S.openAfter = null;
    const list = visibleEntries();
    const e = list.find((x) => x.name === name);
    if (e) openItem(e, list);
  }
}

function drawEntries() {
  const list = visibleEntries();
  const sel = S.selecting;
  if (!list.length) {
    if (S.search.trim()) {
      view().innerHTML = `<div class="section-foot" style="margin-top:10px">${HDI18N.h("這個資料夾裡沒有符合的項目")}</div><div id="deep"></div>`;
      return deepSearch(vpath(S.path));
    }
    view().innerHTML = S.search
      ? `<div class="empty"><b>${HDI18N.h("沒有符合的項目")}</b>${HDI18N.h("試試其他關鍵字")}</div>`
      : `<div class="empty">${I.emptyBox}<b>${HDI18N.h("這裡還沒有檔案")}</b>${S.canUpload ? (isMobile() ? (""+HDI18N.t("點右上角 ⊕ 上傳")+"") : (""+HDI18N.t("把檔案或資料夾拖進這個視窗就能上傳")+"")) : ''}</div>`;
    return;
  }
  const nFiles = list.filter((e) => !e.dir).length, nDirs = list.length - nFiles;
  const total = list.reduce((s, e) => s + (e.dir ? 0 : e.size), 0);
  const foot = `<div class="section-foot" style="text-align:center;margin-top:14px">${[nDirs && nDirs + ' 個資料夾', nFiles && nFiles + ' 個檔案', nFiles && fmtSize(total)].filter(Boolean).join('・')}</div>`;

  if (S.layout === 'grid') {
    view().innerHTML = `<div class="grid">${list
      .map((e, i) => {
        const k = kindOf(e);
        const thumb = canThumb(e);
        return `<button class="cell ${thumb ? 'thumb' : ''}" data-i="${i}"${thumb ? ` data-src="${esc(thumbUrl([...S.path, e.name], e.mtime))}"` : ''}><span class="ic ic-${k}">${I[k]}</span><span>${esc(e.name)}</span>${thumb && k === 'video' ? '<b class="vbadge">▶</b>' : ''}${sel ? `<i class="check ${S.selected.has(e.name) ? 'on' : ''}"></i>` : ''}</button>`;
      })
      .join('')}</div>${foot}`;
    lazyThumbs();
  } else {
    view().innerHTML = `<div class="group">${list
      .map((e, i) => {
        const k = kindOf(e);
        const icon = canThumb(e)
          ? `<span class="ic ic-${k} thumb" data-src="${esc(thumbUrl([...S.path, e.name], e.mtime))}">${I[k]}</span>`
          : `<span class="ic ic-${k}">${I[k]}</span>`;
        const sub = e.dir ? fmtDate(e.mtime) : `${fmtSize(e.size)}・${fmtDate(e.mtime)}`;
        return `<div class="row file tap" data-i="${i}">${sel ? `<i class="check ${S.selected.has(e.name) ? 'on' : ''}"></i>` : ''}${icon}<div class="grow"><div class="name">${esc(e.name)}</div><div class="sub">${sub}</div></div>${
          sel ? '' : e.dir ? I.chev : `<button class="more" data-more="${i}" aria-label="${HDI18N.h("更多")}">${I.more}</button>`
        }</div>`;
      })
      .join('')}</div>${foot}`;
    lazyThumbs();
  }
  if (S.search.trim()) {
    view().insertAdjacentHTML('beforeend', '<div id="deep"></div>');
    deepSearch(vpath(S.path));
  }

  view().querySelectorAll('[data-i]').forEach((el) => {
    const e = list[+el.dataset.i];
    hoverPreview(el, e, [...S.path, e.name]);
    el.onclick = (ev) => {
      hidePreview();
      const more = ev.target.closest('[data-more]');
      if (more) { ev.stopPropagation(); return itemSheet(e); }
      if (S.selecting) return toggleSel(e.name);
      openItem(e, list);
    };
    el.oncontextmenu = (ev) => { ev.preventDefault(); if (!S.selecting) itemSheet(e); };
    longPress(el, () => !S.selecting && itemSheet(e));
  });
}

// ───────── 滑鼠移上去預覽（只在有滑鼠的電腦上）─────────
const canHover = matchMedia('(hover: hover) and (pointer: fine)').matches;
let hoverTimer, hoverEl;
function hidePreview() {
  clearTimeout(hoverTimer);
  if (hoverEl) { hoverEl.querySelector('video')?.pause(); hoverEl.remove(); hoverEl = null; }
}
function hoverPreview(el, e, parts) {
  if (!canHover || e.dir) return;
  const k = kindOf(e);
  if (k !== 'image' && k !== 'video') return;
  el.addEventListener('mouseenter', (ev) => {
    hidePreview();
    if (S.selecting) return;
    let mx = ev.clientX, my = ev.clientY;
    const move = (m) => { mx = m.clientX; my = m.clientY; place(); };
    el.addEventListener('mousemove', move);
    el.addEventListener('mouseleave', () => { el.removeEventListener('mousemove', move); hidePreview(); }, { once: true });
    const place = () => {
      if (!hoverEl) return;
      const w = hoverEl.offsetWidth, h = hoverEl.offsetHeight;
      let x = mx + 18, y = my + 18;
      if (x + w > innerWidth - 8) x = mx - w - 18;
      if (y + h > innerHeight - 8) y = Math.max(8, innerHeight - h - 8);
      hoverEl.style.transform = `translate(${Math.max(8, x)}px, ${y}px)`;
    };
    // 停留一下才出現，滑過去不會一直跳
    hoverTimer = setTimeout(() => {
      const box = document.createElement('div');
      box.className = 'hover-preview';
      const thumb = thumbUrl(parts, e.mtime);
      if (k === 'video') {
        // 用縮圖當封面，影片載入好就無聲自動播放
        box.innerHTML = `<img src="${esc(thumb)}" alt=""><video muted autoplay loop playsinline preload="auto" src="${esc(fileUrl(parts))}"></video><span class="hp-badge">▶ 預覽</span>`;
        const v = box.querySelector('video');
        v.addEventListener('playing', () => box.classList.add('playing'));
        v.addEventListener('error', () => box.classList.add('no-video'));
      } else {
        box.innerHTML = `<img src="${esc(thumb)}" alt="">`;
        // 一般網頁格式、又不會太大的照片，再換成清楚的原圖
        if (WEB_IMG.has(ext(e.name)) && e.size < 15 * 1024 * 1024) {
          const big = new Image();
          big.onload = () => { const im = box.querySelector('img'); if (im) im.src = big.src; };
          big.src = fileUrl(parts);
        }
      }
      box.querySelector('img').addEventListener('error', () => { if (k === 'image') hidePreview(); });
      document.body.appendChild(box);
      hoverEl = box;
      box.querySelector('img').addEventListener('load', place);
      place();
    }, 350);
  });
}
addEventListener('scroll', hidePreview, { passive: true });
addEventListener('hashchange', hidePreview);

function longPress(el, fn) {
  let t;
  el.addEventListener('touchstart', () => (t = setTimeout(() => { t = null; navigator.vibrate?.(10); fn(); }, 550)), { passive: true });
  const cancel = () => clearTimeout(t);
  el.addEventListener('touchend', (e) => { if (t === null) e.preventDefault(); cancel(); });
  el.addEventListener('touchmove', cancel, { passive: true });
}

let thumbObs;
/** 捲到附近才載入縮圖；載入成功才蓋掉圖示（做不出縮圖的檔案就維持圖示） */
function lazyThumbs(root = view()) {
  thumbObs?.disconnect();
  thumbObs = new IntersectionObserver((ents) => {
    for (const en of ents) {
      if (!en.isIntersecting) continue;
      const el = en.target;
      thumbObs.unobserve(el);
      const img = new Image();
      img.onload = () => { el.style.backgroundImage = `url("${el.dataset.src.replace(/"/g, '%22')}")`; el.classList.add('loaded'); };
      img.src = el.dataset.src;
    }
  }, { rootMargin: '300px' });
  root.querySelectorAll('.thumb[data-src]').forEach((el) => thumbObs.observe(el));
}

$('#search').addEventListener('input', (e) => {
  S.search = e.target.value;
  if (S.tab === 'files' && S.path.length) drawEntries();
  else if (S.tab === 'files') renderSharesSearch();
});

/** 搜尋子資料夾（在資料夾裡）或全部分享（在最上層）。結果點了就跳過去 */
let deepTimer, deepSeq = 0;
function deepSearch(scope) {
  clearTimeout(deepTimer);
  const q = S.search.trim();
  const box = $('#deep');
  if (!box || !q) return;
  box.innerHTML = `<div class="section-title">${scope ? (""+HDI18N.t("子資料夾裡")+"") : (""+HDI18N.t("全部分享資料夾")+"")}</div><div class="group"><div class="row"><div class="grow sub">${HDI18N.h("搜尋中…")}</div></div></div>`;
  const seq = ++deepSeq;
  deepTimer = setTimeout(async () => {
    let d;
    try { d = await api('GET', `/api/search?q=${encodeURIComponent(q)}&path=${encodeURIComponent(scope)}`); } catch (e) { if ($('#deep')) $('#deep').innerHTML = `<div class="section-foot">${esc(e.message)}</div>`; return; }
    const box2 = $('#deep');
    if (seq !== deepSeq || !box2) return;
    // 目前資料夾裡的已經列在上面了
    const items = d.items.filter((it) => !scope || it.path.slice(0, it.path.lastIndexOf('/')) !== scope);
    const rel = (p) => { const parts = p.split('/').filter(Boolean); parts.pop(); return parts.join(' › '); };
    box2.innerHTML = `<div class="section-title">${scope ? (""+HDI18N.t("子資料夾裡")+"") : (""+HDI18N.t("全部分享資料夾")+"")}${items.length ? `（${items.length}${d.truncated ? '+' : ''}）` : ''}</div>
      <div class="group">${items.length ? items.map((it, i) => {
        const k = kindOf(it);
        return `<button class="row has-icon" data-d="${i}"><span class="ic ic-${k}">${I[k]}</span><div class="grow"><div class="name">${esc(it.name)}</div><div class="sub">${esc(rel(it.path))}${it.dir ? '' : '・' + fmtSize(it.size)}</div></div>${I.chev}</button>`;
      }).join('') : ("<div class=\"row\"><div class=\"grow sub\">"+HDI18N.h("沒有找到")+"</div></div>")}</div>
      ${d.truncated ? '<div class="section-foot">結果太多，只列出一部分。請輸入更完整的名稱</div>' : ''}`;
    box2.querySelectorAll('[data-d]').forEach((b) => (b.onclick = () => {
      const it = items[+b.dataset.d];
      const parts = it.path.split('/').filter(Boolean);
      S.search = '';
      $('#search').value = '';
      if (it.dir) return goPath(parts);
      S.openAfter = parts.pop();
      goPath(parts);
    }));
  }, 300);
}

function homeDashboard() {
  const local = S.me.local && S.me.admin;
  const setup = local && (!S.shares.length || localStorage.hdWelcomeDismissed !== '1');
  const shortcut = (hash, icon, title, detail) => `<button class="home-tile" data-home="${hash}"><span class="ic ic-green">${icon}</span><span><b>${title}</b><small>${detail}</small></span></button>`;
  return `<section class="home-dashboard">
    ${setup ? `<div class="home-welcome"><div><h2>${HDI18N.h("開始使用 HomeDrop")}</h2><p>${HDI18N.h("設定分享資料夾，再用手機連接你的電腦。")}</p></div><button class="link" id="homeDismiss" aria-label="${HDI18N.h("關閉入門提示")}">${HDI18N.h("關閉")}</button>
    <div class="home-steps"><button data-home="#/settings">${S.shares.length?'✓':'＋'} ${HDI18N.h("設定分享資料夾")}</button><button data-home="#/connect">${HDI18N.h("連接手機")}</button><button data-home="#/backup">${HDI18N.h("備份照片")}</button></div></div>` : ''}
    <div class="section-title">${HDI18N.h("常用功能")}</div><div class="home-shortcuts">
    ${shortcut('#/connect',I.copy,(""+HDI18N.t("連接裝置")+""),(""+HDI18N.t("手機、平板與電腦")+""))}
    ${shortcut('#/backup',I.image,(""+HDI18N.t("備份照片")+""),(""+HDI18N.t("保留原始照片")+""))}
    ${shortcut('#/photos',I.image,(""+HDI18N.t("瀏覽相簿")+""),(""+HDI18N.t("依日期整理")+""))}
    ${local ? shortcut('#/cloud',I.folder,(""+HDI18N.t("雲端與硬碟")+""),(""+HDI18N.t("管理儲存來源")+""))+shortcut('#/settings/storage',I.folder,(""+HDI18N.t("硬碟空間")+""),(""+HDI18N.t("查看剩餘容量")+""))+shortcut('#/settings/trash',I.folder,(""+HDI18N.t("垃圾桶")+""),(""+HDI18N.t("找回誤刪檔案")+""))+shortcut('#/settings',I.user,(""+HDI18N.t("家庭帳號")+""),(""+HDI18N.t("管理使用者與分享")+"")) : ''}
    </div>
    ${local ? ("<div class=\"section-title\">"+HDI18N.h("目前狀態")+"</div><div class=\"group\" id=\"homeStatus\"><div class=\"row sub\">"+HDI18N.h("正在取得狀態…")+"</div></div>"):''}
  </section>`;
}
function bindHomeDashboard(){
  const panel=$('.home-dashboard');if(!panel)return;
  panel.querySelectorAll('[data-home]').forEach(b=>b.onclick=()=>go(b.dataset.home));
  if($('#homeDismiss'))$('#homeDismiss').onclick=()=>{localStorage.hdWelcomeDismissed='1';$('.home-welcome')?.remove()};
  const box=$('#homeStatus');if(!box)return;
  const request=async(path)=>{try{return await api('GET',path)}catch{return null}};
  Promise.all([request('/api/admin/home'),request('/api/admin/devices'),request(cloudBase),S.me.pro?request(cloudBase+'/backup'):null]).then(([disk,devices,cloud,backup])=>{
    if(!document.body.contains(box))return;
    const row=(title,detail,hash)=>`<button class="row" data-href="${hash}"><div class="grow"><div class="name">${esc(title)}</div><div class="sub">${esc(detail)}</div></div>${I.chev}</button>`;
    const volumes=disk?.volumes||[];
    const diskText=volumes.length?volumes.map(v=>v.name+'：剩餘 '+fmtSize(v.free)+(v.low?'（空間不足）':'')).join(' · '):disk?(""+HDI18N.t("尚未設定分享資料夾")+""):(""+HDI18N.t("暫時無法讀取")+"");
    const j=backup?.job;
    box.innerHTML=row((""+HDI18N.t("分享與空間")+""),diskText,'#/settings/storage')+
      row((""+HDI18N.t("已連線裝置")+""),devices?devices.devices.filter(d=>d.online).length+' 台在線':(""+HDI18N.t("暫時無法讀取")+""),'#/settings/devices')+
      row('Google Drive',cloud?(cloud.connected?'已連線 · '+(cloud.email||'Google Drive'):cloud.pending?(""+HDI18N.t("等待授權")+""):(""+HDI18N.t("尚未連線")+"")):(""+HDI18N.t("暫時無法讀取")+""),'#/cloud')+
      (S.me.pro?row((""+HDI18N.t("雙重備份")+""),j?j.message+' · 新增 '+j.uploaded+' · 失敗 '+j.failed:(""+HDI18N.t("尚未設定")+""),'#/cloud'):'');
    box.querySelectorAll('[data-href]').forEach(b=>b.onclick=()=>go(b.dataset.href));
  });
}

function renderSharesSearch() {
  if (!S.search.trim()) return renderShares();
  const local=S.me.local&&S.me.admin;
  view().innerHTML = '<div id="deep"></div>'+(local?("<div class=\"section-title\">"+HDI18N.h("其他儲存空間")+"</div><div class=\"group cloud-backup\"><p class=\"sub\">同時搜尋已掛載硬碟及 Google Drive 授權檔案。搜尋文字會送給 Google（僅在已登入時）。</p><button class=\"btn\" id=\"searchCloud\">"+HDI18N.h("搜尋其他儲存空間")+"</button></div><div id=\"searchCloudResults\"></div>"):'');
  deepSearch('');
  if($('#searchCloud'))$('#searchCloud').onclick=()=>unifiedCloudSearch(S.search.trim(),$('#searchCloudResults'),$('#searchCloud'));
}
async function unifiedCloudSearch(q,box,btn){
  if(!q||!box)return;
  btn.disabled=true;box.innerHTML='<div class="spinner"></div>';
  try{
    const status=await api('GET',cloudBase);
    const providers=[['mount',(""+HDI18N.t("本機／外接硬碟")+""),!!status.mount],['google','Google Drive',status.connected]];
    const rows=await Promise.all(providers.map(async([provider,title,ready])=>{
      if(!ready)return {provider,title,ready:false};
      try{return {provider,title,ready:true,...await api('GET',cloudBase+'/search?'+cloudQuery({provider,q}))}}
      catch(e){return {provider,title,ready:true,error:e.message}}
    }));
    if(!box.isConnected)return;
    box.innerHTML=rows.map((r,k)=>`<div class="section-title">${esc(r.title)}</div><div class="group">${!r.ready?("<div class=\"row sub\">"+HDI18N.h("尚未連接此來源")+"</div>"):r.error?`<div class="row sub">${esc(r.error)}</div>`:r.files?.length?r.files.map((f,i)=>`<button class="row has-icon" data-search-provider="${k}" data-result="${i}"><span class="ic ic-folder">${f.dir?I.folder:cloudIsPhoto(f)?I.image:I.file}</span><div class="grow"><div class="name">${esc(f.name)}</div><div class="sub">${esc(r.provider==='mount'?f.id:(f.dir?(""+HDI18N.t("資料夾")+""):f.size?fmtSize(+f.size):'Google Drive 檔案'))}</div></div>${I.chev}</button>`).join(''):("<div class=\"row sub\">"+HDI18N.h("沒有找到")+"</div>")}</div>${r.partial?'<div class="section-foot">只顯示部分結果，請縮小搜尋範圍。</div>':''}`).join('');
    box.querySelectorAll('[data-search-provider]').forEach(b=>b.onclick=()=>{
      const r=rows[+b.dataset.searchProvider],f=r.files[+b.dataset.result];
      if(f.dir){Cloud.provider=r.provider;cloudReset();Cloud.trail=[{id:f.id,name:f.name}];go('#/cloud')}
      else if(cloudIsPhoto(f)){Cloud.files=r.files;cloudPhotoViewer(f,r.provider)}
      else cloudFileActions(f,r.provider);
    });
  }catch(e){if(box.isConnected)box.textContent=e.message}
  finally{btn.disabled=false}
}

async function renderShares() {
  setNav({ title: S.me.server_name || 'HomeDrop', actions: [], search: true });
  view().innerHTML = '<div class="spinner"></div>';
  try {
    S.shares = (await api('GET', '/api/shares')).shares;
  } catch (e) { return fail(e); }
  await Prefs.load();
  if (!S.me.local && S.shares.length === 1 && !S.autoEntered && !Prefs.fav.length && !Prefs.recent.length) {
    S.autoEntered = true;
    return goPath([S.shares[0].name]);
  }
  S.autoEntered = true;
  const who = S.me.signed_in ? `已登入：${S.me.name}` : (""+HDI18N.t("訪客模式")+"");
  const favHtml = Prefs.fav.length ? `<div class="section-title">${I.star.replace('<svg', '<svg width="13" height="13" style="vertical-align:-1px;fill:var(--orange);stroke:var(--orange)"')} ${HDI18N.h("我的最愛")}</div><div class="group">${prefRows(Prefs.fav, 'fv')}</div>` : '';
  const rcShow = Prefs.recent.slice(0, S.recentAll ? 30 : 5);
  const rcHtml = Prefs.recent.length ? `<div class="section-title" style="display:flex">${HDI18N.h("最近使用")}<span style="flex:1"></span><button class="link" id="rcClear" style="font-size:13px;text-transform:none">${HDI18N.h("清除")}</button></div><div class="group">${prefRows(rcShow, 'rc')}${Prefs.recent.length > 5 && !S.recentAll ? ("<button class=\"row action\" id=\"rcMore\" style=\"justify-content:center\">"+HDI18N.h("顯示全部")+"</button>") : ''}</div>` : '';
  if(S.tab!=='files'||S.path.length)return;
  if(S.search.trim())return renderSharesSearch();
  view().innerHTML = homeDashboard() + favHtml + rcHtml + (S.shares.length
    ? `<div class="section-title">${HDI18N.h("分享資料夾")}</div><div class="group">${S.shares
        .map((s, i) => `<button class="row has-icon" data-i="${i}"><span class="ic ${s.iso ? 'ic-indigo' : 'ic-folder'}">${s.iso ? I.disc : I.folder}</span><div class="grow"><div class="name">${esc(s.name)}${s.private?' 🔒':''}</div>${s.iso ? ("<div class=\"sub\">"+HDI18N.h("打開中的 ISO・唯讀")+"</div>") : ''}${s.ok ? '' : ("<div class=\"sub\" style=\"color:var(--red)\">"+HDI18N.h("資料夾不存在")+"</div>")}</div>${I.chev}</button>`)
        .join('')}</div><div class="section-foot">${esc(who)}</div>`
    : `<div class="empty">${I.emptyBox}<b>${HDI18N.h("沒有可瀏覽的分享")}</b>${S.me.admin ? (""+HDI18N.t("到「設定」新增一個分享資料夾")+"") : (""+HDI18N.t("請聯絡管理員")+"")}</div>`);
  if (S.me.local && S.me.admin) {
    view().insertAdjacentHTML('beforeend',storageSources('files'));
    bindStorageSources('files');
  }
  bindHomeDashboard();
  view().querySelectorAll('[data-i]').forEach((b) => (b.onclick = () => goPath([S.shares[+b.dataset.i].name])));
  view().querySelectorAll('[data-fv]').forEach((b) => {
    const it = Prefs.fav[+b.dataset.fv];
    b.onclick = () => openPref(it);
    const menu = () => actionSheet(it.name, [{ label: (""+HDI18N.t("打開")+""), run: () => openPref(it) }, { label: (""+HDI18N.t("從我的最愛移除")+""), danger: true, run: async () => { await Prefs.toggle(it.path, it.dir); renderShares(); } }]);
    b.oncontextmenu = (ev) => { ev.preventDefault(); menu(); };
    longPress(b, menu);
  });
  view().querySelectorAll('[data-rc]').forEach((b) => (b.onclick = () => openPref(rcShow[+b.dataset.rc])));
  if ($('#rcMore')) $('#rcMore').onclick = () => { S.recentAll = true; renderShares(); };
  if ($('#rcClear')) $('#rcClear').onclick = () => confirmSheet('清除最近使用的紀錄？檔案本身不受影響。', (""+HDI18N.t("清除")+""), async () => { await Prefs.clearRecent(); renderShares(); });
}

function sortSheet() {
  const opts = [['name', (""+HDI18N.t("名稱")+"")], ['date', (""+HDI18N.t("修改日期")+"")], ['size', (""+HDI18N.t("大小")+"")], ['kind', (""+HDI18N.t("種類")+"")]];
  actionSheet((""+HDI18N.t("排序方式")+""), [
    ...opts.map(([k, l]) => ({ label: (S.sort === k ? '✓ ' : '') + l, run: () => { S.sort = localStorage.hdSort = k; drawEntries(); } })),
    { label: S.layout === 'grid' ? (""+HDI18N.t("以列表顯示")+"") : (""+HDI18N.t("以圖示顯示")+""), icon: S.layout === 'grid' ? I.list : I.grid, run: () => { S.layout = localStorage.hdLayout = S.layout === 'grid' ? 'list' : 'grid'; drawEntries(); } },
    { label: (""+HDI18N.t("整個資料夾下載為 ZIP")+""), icon: I.zip, run: () => zipDownload(S.path) },
    { label: (""+HDI18N.t("打包分享至 Gmail / Drive / LINE")+""), icon: I.shareOut, run: () => zipShare([...S.path]) },
    { label: (""+HDI18N.t("照片投影片播放")+""), icon: I.play, run: slideshowHere },
    { label: Prefs.isFav(vpath(S.path)) ? '把這個資料夾從我的最愛移除' : '把這個資料夾加入我的最愛', icon: I.star, run: () => Prefs.toggle(vpath(S.path), true).catch(fail) },
  ]);
}

function addSheet() {
  const acts = [
    { label: isMobile() ? (""+HDI18N.t("照片或檔案")+"") : (""+HDI18N.t("上傳檔案")+""), icon: I.upload, run: () => $('#pickFiles').click() },
  ];
  if (!isMobile() || !/iPhone|iPad/.test(navigator.userAgent)) acts.push({ label: (""+HDI18N.t("上傳資料夾")+""), icon: I.folder, run: () => $('#pickDir').click() });
  acts.push({ label: (""+HDI18N.t("新增資料夾")+""), icon: I.newFolder, run: newFolder });
  if (S.canWrite && S.path.length) acts.push({ label: (""+HDI18N.t("請別人傳檔案到這裡（收件連結）")+""), icon: I.inbox, run: () => requestSheet(S.path) });
  actionSheet('', acts);
}

function newFolder() {
  prompt2((""+HDI18N.t("新增資料夾")+""), (""+HDI18N.t("資料夾名稱")+""), (""+HDI18N.t("未命名資料夾")+""), async (name) => {
    if (!name) throw new Error((""+HDI18N.t("請輸入名稱")+""));
    await api('POST', '/api/mkdir', { path: vpath(S.path), name });
    toast((""+HDI18N.t("已建立")+""));
    renderFiles();
  });
}

function itemSheet(e) {
  const p = [...S.path, e.name];
  const acts = [];
  const fav = Prefs.isFav(vpath(p));
  acts.push({ label: fav ? (""+HDI18N.t("從我的最愛移除")+"") : (""+HDI18N.t("加入我的最愛")+""), icon: I.star, run: () => Prefs.toggle(vpath(p), !!e.dir).catch(fail) });
  if (e.dir) {
    acts.push({ label: (""+HDI18N.t("開啟")+""), icon: I.folder, run: () => goPath(p) });
    acts.push({ label: (""+HDI18N.t("以相簿檢視")+""), icon: I.image, run: () => go('#/photos/' + p.map(encodeURIComponent).join('/')) });
    if (S.canWrite) acts.push({ label: (""+HDI18N.t("建立分享連結")+""), icon: I.shareOut, run: () => linkSheet(p) });
    if (S.canWrite) acts.push({ label: (""+HDI18N.t("建立收件連結（別人傳檔給你）")+""), icon: I.inbox, run: () => requestSheet(p) });
    acts.push({ label: (""+HDI18N.t("下載為 ZIP")+""), icon: I.zip, run: () => zipDownload(S.path, [e.name]) });
    acts.push({ label: (""+HDI18N.t("打包分享至 Gmail / Drive / LINE")+""), icon: I.shareOut, run: () => zipShare([...S.path], [e.name]) });
  }
  else {
    if (ext(e.name) === 'iso' && S.me.admin && !S.iso) acts.push({ label: (""+HDI18N.t("打開 ISO")+""), icon: I.disc, run: () => openIso(p) });
    acts.push({ label: (""+HDI18N.t("下載")+""), icon: I.download, run: () => download(p) });
    if (S.canWrite) acts.push({ label: (""+HDI18N.t("QR Code 給別人下載")+""), icon: I.qr, run: () => fileQr(p) });
    if (canShareFiles()) acts.push({ label: (""+HDI18N.t("分享…")+""), icon: I.shareOut, run: () => shareFiles([e]) });
    acts.push({ label: (""+HDI18N.t("打包分享至 Gmail / Drive / LINE")+""), icon: I.shareOut, run: () => zipShare([...S.path], [e.name]) });
    if (S.me.local && S.me.os === 'macos') acts.push({ label: (""+HDI18N.t("用 AirDrop 傳送")+""), icon: I.airdrop, run: () => airdrop([vpath(p)]) });
  }
  if (S.me.local) acts.push({ label: S.me.os === 'windows' ? (""+HDI18N.t("在檔案總管中顯示")+"") : (""+HDI18N.t("在 Finder 中顯示")+""), icon: I.finder, run: () => api('POST', '/api/reveal', { path: vpath(p) }).catch(fail) });
  acts.push({ label: (""+HDI18N.t("複製連結")+""), icon: I.copy, run: () => copyText(location.origin + fileUrl(p)) });
  if (S.canWrite) {
    acts.push({ label: (""+HDI18N.t("重新命名")+""), icon: I.pencil, run: () => rename(e) });
    acts.push({ label: (""+HDI18N.t("刪除")+""), icon: I.trash, danger: true, run: () => del([e.name]) });
  }
  actionSheet(e.name + (e.dir ? '' : `・${fmtSize(e.size)}`), acts);
}

/** 打開 ISO：伺服器唯讀掛載，變成一個獨立的分享 */
async function openIso(p) {
  toast((""+HDI18N.t("正在打開 ISO…")+""));
  try {
    const r = await api('POST', '/api/iso/open', { path: vpath(p) });
    goPath([r.name]);
  } catch (e) { fail(e); }
}

function isoSheet(name) {
  const acts = [];
  if (S.me.local && S.me.admin) acts.push({ label: S.me.os === 'windows' ? (""+HDI18N.t("在檔案總管打開（可安裝軟體）")+"") : (""+HDI18N.t("在 Finder 打開")+""), icon: I.finder, run: () => api('POST', '/api/reveal', { path: vpath([name]) }).catch(fail) });
  acts.push({ label: (""+HDI18N.t("當成網路磁碟機使用")+""), icon: I.drive, run: () => isoDrive(name) });
  if (S.me.admin) acts.push({ label: (""+HDI18N.t("退出 ISO")+""), icon: I.disc, danger: true, run: async () => {
    try { await api('POST', '/api/iso/eject', { name }); toast((""+HDI18N.t("已退出 ISO")+"")); go('#/files'); } catch (e) { fail(e); }
  } });
  actionSheet(name, acts);
}

async function isoDrive(name) {
  let info;
  try { info = await api('GET', '/api/info'); } catch (e) { return fail(e); }
  const url = info.primary + '/dav';
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>${HDI18N.h("當成網路磁碟機使用")}</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body">
      <div class="group"><div class="row"><div class="grow"><div class="sub">${HDI18N.h("網路位置")}</div><div class="mono" style="word-break:break-all">${esc(url)}</div></div></div>
      <button class="row action" id="isoCopy" style="justify-content:center">複製網址</button>
      <button class="row action" id="isoHow" style="justify-content:center">${HDI18N.h("查看連線步驟")}</button></div>
      <div class="section-foot">連上之後，裡面會有一個資料夾「<span>${esc(name)}</span>」。已經連上 HomeDrop 的電腦，重新整理就會看到。</div>
      <div class="section-foot">Windows 從網路磁碟機預設不能複製超過 50 MB 的檔案。安裝大型軟體時，請下載整個 ISO，在那台電腦上點兩下打開。</div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  $('#isoCopy', sh).onclick = () => copyText(url);
  $('#isoHow', sh).onclick = () => { closeSheet(); go('#/connect'); };
}

/** 打包成 ZIP 下載；names 省略 = 整個目前資料夾 */
async function zipDownload(dirParts, names) {
  try {
    toast((""+HDI18N.t("正在準備 ZIP…")+""));
    const r = await api('POST', '/api/zip', { path: vpath(dirParts), names });
    const a = document.createElement('a');
    a.href = r.url;
    document.body.appendChild(a);
    a.click();
    a.remove();
  } catch (e) { fail(e); }
}

/** ZIP 先準備，再由第二次點擊開啟系統分享（保留使用者操作授權）。
 * 限制瀏覽器暫存記憶體 24 MiB；大型 ZIP 保留既有串流下載。
 * 不會跳過使用者操作擅自將私人檔案上傳至任何服務。
 */
const ZIP_SHARE_LIMIT = 24 * 1024 * 1024;
/** 直接傳照片不經過打包，但一樣要先放進瀏覽器記憶體 */
const PHOTO_SHARE_LIMIT = 100 * 1024 * 1024;
/** Gmail 附件上限 25 MB，寄出時會變大約三分之一 */
const GMAIL_LIMIT = 18 * 1024 * 1024;

/** 讀進記憶體；超過 limit 就停下來回傳 null */
async function fetchLimited(url, limit) {
  const resp = await fetch(url);
  if (!resp.ok) throw new Error('讀取檔案失敗');
  if (!resp.body) return null;
  const reader = resp.body.getReader();
  const chunks = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) return { chunks, total };
      total += value.byteLength;
      if (total > limit) {
        await reader.cancel();
        return null;
      }
      chunks.push(value);
    }
  } finally { reader.releaseLock(); }
}

/** 手機沒用 HTTPS 時，瀏覽器不給網頁開系統分享面板 */
async function shareNeedsHttps() {
  let on = false;
  try { on = (await api('GET', '/api/info')).https; } catch { /* 當成沒開 */ }
  const acts = [];
  if (on) acts.push({ label: '查看怎麼用安全連線打開', icon: I.lock, run: () => go('#/connect') });
  else if (S.me.admin) acts.push({ label: '到設定開啟安全連線', icon: I.lock, run: () => go('#/settings') });
  actionSheet('手機瀏覽器規定要用安全連線（HTTPS），才能直接分享到其他 App。' + (on ? '' : S.me.admin ? '' : '請管理員到「設定」開啟安全連線。'), acts);
}

/** names 省略 = 整個目前資料夾；entries 是選到的項目，全是照片影片時可以不打包 */
async function zipShare(dirParts, names, entries) {
  if (names && !names.length) return;
  const size = (entries || []).reduce((n, e) => n + (e.size || 0), 0);
  if (entries && canShareFiles() && entries.length <= 30 && size <= PHOTO_SHARE_LIMIT && entries.every((e) => !e.dir && isMediaName(e.name))) {
    return actionSheet(`${entries.length} 個照片或影片，共 ${fmtSize(size)}`, [
      { label: (""+HDI18N.t("直接傳照片（不用解壓縮）")+""), icon: I.image, run: () => photoShare(dirParts, entries) },
      { label: (""+HDI18N.t("打包成 ZIP 再傳")+""), icon: I.zip, run: () => zipShare2(dirParts, names) },
    ]);
  }
  return zipShare2(dirParts, names);
}

async function photoShare(dirParts, entries) {
  try {
    const files = [];
    for (const e of entries) {
      toast(`正在準備 ${files.length + 1} / ${entries.length}…`);
      const parts = [...dirParts, e.name];
      const got = await fetchLimited(fileUrl(parts), PHOTO_SHARE_LIMIT);
      if (!got) throw new Error('檔案太大，請改用下載');
      files.push(new File(got.chunks, e.name, { type: mediaMime(e.name) }));
    }
    const share = { files };
    if (!navigator.canShare(share)) {
      return actionSheet('這支手機不能直接分享這些格式，可以改用 ZIP。', [{ label: (""+HDI18N.t("打包成 ZIP 再傳")+""), icon: I.zip, run: () => zipShare2(dirParts, entries.map((e) => e.name)) }]);
    }
    actionSheet('準備好了，選擇 LINE、Gmail 或其他 App。', [
      { label: (""+HDI18N.t("開啟系統分享")+""), icon: I.shareOut, run: async () => {
        try { await navigator.share(share); }
        catch (err) { if (err.name !== 'AbortError') toast('這裡無法使用系統分享，請改用下載', true); }
      }},
    ]);
  } catch (err) { fail(err); }
}
const mediaMime = (n) => ({ jpg: 'image/jpeg', jpeg: 'image/jpeg', png: 'image/png', gif: 'image/gif', webp: 'image/webp', heic: 'image/heic', heif: 'image/heif', avif: 'image/avif', mp4: 'video/mp4', m4v: 'video/mp4', mov: 'video/quicktime', webm: 'video/webm', '3gp': 'video/3gpp' }[ext(n)] || 'application/octet-stream');

async function zipShare2(dirParts, names) {
  try {
    toast((""+HDI18N.t("正在準備 ZIP…")+""));
    const r = await api('POST', '/api/zip', { path: vpath(dirParts), names, measure: true });
    const name = decodeURIComponent(r.url.split('/').pop());
    const info = `${r.files} 個檔案，打包前共 ${fmtSize(r.size)}。`;
    const tip = r.fixed > GMAIL_LIMIT ? (""+HDI18N.t("超過 Gmail 附件大約 18 MB 的上限，建議改用 Google Drive。")+"") : '';
    const save = () => {
      const a = document.createElement('a');
      a.href = r.url; a.download = name; document.body.appendChild(a); a.click(); a.remove();
      toast('下載後可於 Gmail 附加檔案、Google Drive 上傳或 LINE 傳送');
    };
    const dl = { label: (""+HDI18N.t("下載 ZIP")+""), icon: I.download, run: save };
    // 坐在開著 HomeDrop 的電腦前：直接放到「下載」並選取，或上傳 Drive
    if (S.me.local && S.me.admin && !isMobile()) {
      let drive = false;
      try { drive = (await api('GET', '/api/admin/cloud')).connected; } catch { /* 沒連接就不顯示 */ }
      const acts = [{ label: S.me.os === 'windows' ? (""+HDI18N.t("存到「下載」並在檔案總管選取")+"") : (""+HDI18N.t("存到「下載」並在 Finder 選取")+""), icon: I.finder, run: () => sendZip(r.url, 'save') }];
      if (drive) acts.push({ label: (""+HDI18N.t("上傳到 Google Drive")+""), icon: I.upload, run: () => sendZip(r.url, 'drive') });
      return actionSheet(info + tip, acts);
    }
    const fallback = (why = '') => actionSheet(info + (why || tip || '下載 ZIP 後可自行附加至 Gmail、Google Drive 或 LINE。'), [dl]);
    if (isMobile() && !window.isSecureContext) {
      return actionSheet(info + tip, [dl, { label: (""+HDI18N.t("為什麼不能直接分享？")+""), icon: I.lock, run: shareNeedsHttps }]);
    }
    if (!canShareFiles() || typeof navigator.share !== 'function') return fallback();
    const big = '超過 24 MB，手機瀏覽器不能直接分享。請先下載，再到 Google Drive 或 LINE 選取。';
    if (r.fixed > ZIP_SHARE_LIMIT) return fallback(big); // 一定超過，不用白等
    const got = await fetchLimited(r.url, ZIP_SHARE_LIMIT);
    if (!got) return fallback(big);
    const file = new File(got.chunks, name, { type: 'application/zip' });
    const share = { files: [file] };
    if (!navigator.canShare(share)) return fallback();
    actionSheet(`ZIP 已準備好（${fmtSize(got.total)}）。` + (got.total > GMAIL_LIMIT ? (""+HDI18N.t("超過 Gmail 附件大約 18 MB 的上限，建議改用 Google Drive。")+"") : '選擇 Gmail、Google Drive、LINE 或其他 App。'), [
      { label: (""+HDI18N.t("開啟系統分享")+""), icon: I.shareOut, run: async () => {
        try { await navigator.share(share); }
        catch (err) { if (err.name !== 'AbortError') fallback(); }
      }},
      dl,
    ]);
  } catch (err) { fail(err); }
}

/** 本機打包：to = save（存到下載）或 drive（上傳 Google Drive），顯示進度，可取消 */
async function sendZip(url, to) {
  let id;
  try { id = (await api('POST', url.split('/').slice(0, 4).join('/') + '/' + to)).id; } catch (e) { return fail(e); }
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><button class="x">${HDI18N.h("取消")}</button><b>${to === 'drive' ? (""+HDI18N.t("上傳到 Google Drive")+"") : (""+HDI18N.t("存到「下載」")+"")}</b><span></span></div>
    <div class="form-body"><div class="group"><div class="row"><div class="grow"><div id="szText" role="status">${HDI18N.h("正在打包…")}</div>
      <progress id="szBar" class="send-bar" max="100"></progress></div></div></div>
      <div id="szActs"></div></div>`, 'form');
  let open = true;
  sheetClose = () => { open = false; };
  let ended = false;
  $('.x', sh).onclick = async () => {
    if (ended) return closeSheet();
    $('.x', sh).disabled = true;
    try { await api('POST', `/api/send/${id}/cancel`); } catch (e) { $('.x', sh).disabled = false; fail(e); }
  };
  while (true) {
    await new Promise((r) => setTimeout(r, 400));
    let s;
    try { s = await api('GET', '/api/send/' + id); }
    catch (e) { if (e.offline) continue; if (open) closeSheet(); return fail(e); }
    const skipped = s.skipped ? `有 ${s.skipped} 個檔案讀不到，沒有放進去。` : '';
    if (s.phase === 'zip' || s.phase === 'upload') {
      if (!open || !$('#szText', sh)) { open = false; continue; } // 面板關掉後在背景繼續
      $('#szText', sh).textContent = (s.phase === 'zip' ? (""+HDI18N.t("正在打包…")+"") : (""+HDI18N.t("正在上傳…")+"")) + (s.total ? ` ${fmtSize(Math.min(s.sent, s.total))} / ${fmtSize(s.total)}` : '');
      if (s.total) $('#szBar', sh).value = Math.min(99, (s.sent / s.total) * 100);
      continue;
    }
    ended = true;
    if (!$('#szText', sh)) open = false;
    if (s.phase === 'cancelled') { if (open) closeSheet(); return toast((""+HDI18N.t("已取消")+"")); }
    if (s.phase === 'error') {
      if (!open) return toast('打包傳送失敗：' + s.error, true); // 不蓋掉使用者正在用的面板
      closeSheet();
      return alertSheet('打包傳送失敗', s.error);
    }
    if (!open) return toast((to === 'drive' ? (""+HDI18N.t("已上傳到 Google Drive")+"") : (""+HDI18N.t("已存到「下載」")+"")) + (skipped ? '，' + skipped : ''));
    const x = $('.x', sh);
    x.disabled = false;
    x.textContent = (""+HDI18N.t("完成")+"");
    $('#szBar', sh).remove();
    $('#szText', sh).textContent = `${s.name}（${fmtSize(s.size)}）`;
    const tip = to === 'drive' ? (""+HDI18N.t("檔案只有你自己看得到。要給別人，請在 Google Drive 按「共用」。")+"")
      : `${HDI18N.t("已在資料夾裡選取好，把它拖進 LINE 或 Gmail 就能傳。")}${s.size > GMAIL_LIMIT ? (""+HDI18N.t("超過 Gmail 附件大約 18 MB 的上限，建議改用 Google Drive。")+"") : ''}`;
    const site = (u) => () => window.open(u, '_blank', 'noopener,noreferrer');
    const acts = to === 'drive' ? [[(""+HDI18N.t("在 Google Drive 打開")+""), site(s.link || 'https://drive.google.com/drive/my-drive')]]
      : [[(""+HDI18N.t("再次顯示檔案")+""), () => api('POST', `/api/send/${id}/reveal`).catch(fail)], [(""+HDI18N.t("打開 Gmail")+""), site('https://mail.google.com/mail/?view=cm&fs=1')], [(""+HDI18N.t("打開 Google Drive")+""), site('https://drive.google.com/drive/my-drive')]];
    $('#szActs', sh).innerHTML = `<div class="section-foot">${skipped ? `<b>${esc(skipped)}</b><br>` : ''}${esc(tip)}</div><div class="group" style="margin-top:14px">${acts.map((a, i) => `<button class="row action" data-i="${i}" style="justify-content:center">${esc(a[0])}</button>`).join('')}</div>`;
    sh.querySelectorAll('#szActs [data-i]').forEach((b) => (b.onclick = acts[+b.dataset.i][1]));
    return;
  }
}

async function download(parts) {
  if (!(await readable(parts))) return;
  Prefs.add(vpath(parts), false);
  const a = document.createElement('a');
  a.href = fileUrl(parts, true);
  a.download = parts[parts.length - 1];
  document.body.appendChild(a);
  a.click();
  a.remove();
}

/** 系統分享面板（含 AirDrop）只在手機上提供；電腦上的 App 視窗用「下載」「在 Finder / 檔案總管中顯示」 */
function canShareFiles() {
  return typeof navigator.canShare === 'function' && window.isSecureContext && isMobile();
}

async function shareFiles(list) {
  try {
    toast((""+HDI18N.t("準備中…")+""));
    const files = await Promise.all(list.map(async (e) => {
      const b = await (await fetch(fileUrl(e.parts || [...S.path, e.name]))).blob();
      return new File([b], e.name, { type: b.type });
    }));
    if (!navigator.canShare({ files })) throw Object.assign(new Error(), { name: 'NotAllowedError' });
    await navigator.share({ files });
  } catch (e) {
    if (e.name === 'AbortError') return; // 使用者自己取消
    // 瀏覽器不允許分享（檔案太大準備太久、或不支援）：改成直接下載
    toast('這裡無法使用系統分享，已改為下載');
    list.forEach((f, i) => setTimeout(() => download(f.parts || [...S.path, f.name]), i * 400));
  }
}

async function airdrop(paths) {
  try {
    await api('POST', '/api/airdrop', { paths });
    toast('已開啟 AirDrop 視窗');
  } catch (e) { fail(e); }
}

function rename(e) {
  prompt2((""+HDI18N.t("重新命名")+""), '新名稱', e.name, async (name) => {
    if (!name || name === e.name) return;
    await api('POST', '/api/rename', { path: vpath([...S.path, e.name]), name });
    toast('已重新命名');
    renderFiles();
  });
}

function del(names) {
  const label = names.length === 1 ? `刪除「${names[0]}」` : `${HDI18N.t("刪除")} ${names.length} 個項目`;
  confirmSheet(`會移到垃圾桶，${S.me.admin ? '可在「設定 → 垃圾桶」還原' : '管理員可以還原'}`, label, async () => {
    try {
      await api('POST', '/api/delete', { paths: names.map((n) => vpath([...S.path, n])) });
      toast('已移到垃圾桶');
      exitSelect(false);
      renderFiles();
    } catch (e) { fail(e); }
  });
}

async function copyText(t) {
  try { await navigator.clipboard.writeText(t); toast((""+HDI18N.t("已複製")+"")); }
  catch {
    const ta = document.createElement('textarea');
    ta.value = t; document.body.appendChild(ta); ta.select();
    document.execCommand('copy'); ta.remove(); toast((""+HDI18N.t("已複製")+""));
  }
}

// ── 選取模式 ──
function enterSelect() {
  S.selecting = true;
  S.selected.clear();
  setNav({
    title: (""+HDI18N.t("選取項目")+""),
    actions: [
      { label: '全選', run: () => { const all = visibleEntries(); if (S.selected.size === all.length) S.selected.clear(); else all.forEach((e) => S.selected.add(e.name)); drawEntries(); updateSelBar(); } },
      { label: (""+HDI18N.t("完成")+""), bold: true, run: () => exitSelect(true) },
    ],
    search: false,
  });
  $('#tabbar').classList.add('selecting');
  const bar = document.createElement('div');
  bar.className = 'select-bar';
  bar.id = 'selBar';
  const local = S.me.local && S.me.os === 'macos';
  bar.innerHTML = `
    <button id="sbDl">${I.download}${HDI18N.h("下載")}</button>
    ${local ? `<button id="sbAd">${I.airdrop}AirDrop</button>` : ''}
    <button id="sbSh">${I.shareOut}${HDI18N.h("打包分享")}</button>
    ${S.canWrite ? `<button id="sbDel" class="danger">${I.trash}${HDI18N.h("刪除")}</button>` : ''}`;
  document.body.appendChild(bar);
  const picked = () => S.entries.filter((e) => S.selected.has(e.name));
  $('#sbDl').onclick = () => {
    const sel = picked();
    // 只選一個檔案就直接下載；多個或含資料夾就打包成一個 ZIP
    if (sel.length === 1 && !sel[0].dir) return download([...S.path, sel[0].name]);
    zipDownload(S.path, sel.map((e) => e.name));
  };
  if (local) $('#sbAd').onclick = () => airdrop(picked().filter((e) => !e.dir).map((e) => vpath([...S.path, e.name])));
  if ($('#sbSh')) $('#sbSh').onclick = () => zipShare([...S.path], picked().map((e) => e.name), picked());
  if ($('#sbDel')) $('#sbDel').onclick = () => del([...S.selected]);
  drawEntries();
  updateSelBar();
}
function exitSelect(redraw) {
  if (!S.selecting) return;
  S.selecting = false;
  S.selected.clear();
  $('#selBar')?.remove();
  $('#tabbar').classList.remove('selecting');
  if (redraw) renderFiles();
}
function toggleSel(n) {
  S.selected.has(n) ? S.selected.delete(n) : S.selected.add(n);
  drawEntries();
  updateSelBar();
}
function updateSelBar() {
  $('#title').textContent = S.selected.size ? `已選取 ${S.selected.size} 項` : (""+HDI18N.t("選取項目")+"");
  document.querySelectorAll('#selBar button').forEach((b) => (b.disabled = !S.selected.size));
}

// ── 預覽 ──
async function readable(p) {
  try {
    const r = await fetch(fileUrl(p), { headers: { Range: 'bytes=0-0' } });
    if (r.ok) return true;
    const d = await r.json().catch(() => null);
    alertSheet('無法開啟檔案', (d && d.error) || `${HDI18N.t("錯誤")} ${r.status}`);
  } catch { goOffline(); }
  return false;
}

function alertSheet(title, msg) {
  const sh = openSheet(`<div class="acts"><div class="head" style="font-size:15px;line-height:1.5;text-align:left;padding:18px"><b style="display:block;font-size:17px;margin-bottom:6px;color:var(--text)">${esc(title)}</b>${esc(msg)}</div></div><button class="cancel">好</button>`);
  $('.cancel', sh).onclick = closeSheet;
}

// 不可以叫 open：會蓋掉 window.open，所有「開新視窗」都會變成找檔案
async function openItem(e, list) {
  const p = [...S.path, e.name];
  if (e.dir) return goPath(p);
  if (!(await readable(p))) return;
  Prefs.add(vpath(p), false);
  const k = kindOf(e);
  const previewable = k === 'image' || k === 'video' || k === 'audio' || k === 'pdf' || ['txt', 'md', 'json', 'csv', 'log'].includes(ext(e.name)) || k === 'code';
  if (!previewable) return itemSheet(e);
  viewer(list.filter((x) => !x.dir), e);
}

const fmtTime = (t) => { t = Math.floor(t); const h = Math.floor(t / 3600), m = Math.floor((t % 3600) / 60), x = String(t % 60).padStart(2, '0'); return h ? `${h}:${String(m).padStart(2, '0')}:${x}` : `${m}:${x}`; };
/** 影片看到哪（存在這台裝置的瀏覽器，最多記 200 部） */
const Resume = {
  all() { try { return JSON.parse(localStorage.hd_resume || '{}'); } catch { return {}; } },
  get(k) { return this.all()[k]?.t || 0; },
  set(k, t) {
    const a = this.all();
    if (t) a[k] = { t, at: Date.now() }; else delete a[k];
    const keys = Object.keys(a);
    if (keys.length > 200) keys.sort((x, y) => a[x].at - a[y].at).slice(0, keys.length - 200).forEach((x) => delete a[x]);
    localStorage.hd_resume = JSON.stringify(a);
  },
};

function viewer(files, cur, opts = {}) {
  let idx = files.indexOf(cur);
  let rotated = false;
  let slide = null; // 投影片計時器
  let onPinch = null; // 用兩指放大時，載入更清楚的預覽
  const pinched = () => (window.visualViewport?.scale || 1) > 1.05;
  const vv = () => { if (pinched()) onPinch?.(); };
  window.visualViewport?.addEventListener('resize', vv);
  const bust = {};  // 旋轉過的檔案：重新載入圖片
  const v = document.createElement('div');
  v.className = 'viewer';
  document.body.appendChild(v);
  document.body.style.overflow = 'hidden';
  const close = () => {
    stopSlide();
    saveVideo();
    v.remove(); document.body.style.overflow = ''; removeEventListener('keydown', key); window.visualViewport?.removeEventListener('resize', vv);
    if (rotated && S.tab === 'files' && S.path.length) renderFiles(); // 更新列表縮圖
  };
  const images = () => files.filter((f) => kindOf(f) === 'image');
  const stopSlide = () => { clearInterval(slide); slide = null; v.classList.remove('sliding'); };
  const startSlide = () => {
    if (!images().length) return toast('這裡沒有照片');
    if (kindOf(files[idx]) !== 'image') { idx = files.indexOf(images()[0]); }
    v.classList.add('sliding');
    draw();
    slide = setInterval(() => {
      let n = idx;
      do { n = (n + 1) % files.length; } while (kindOf(files[n]) !== 'image');
      idx = n;
      draw();
    }, 4000);
    toast('投影片播放中・點一下畫面或按 Esc 停止');
  };
  const saveVideo = () => {
    const vid = $('video', v);
    if (!vid || !vid.duration || vid.duration < 60) return;
    const key = vpath(files[idx].parts || [...S.path, files[idx].name]);
    // 快看完了就不記
    Resume.set(key, vid.currentTime > 5 && vid.currentTime < vid.duration - 15 ? Math.floor(vid.currentTime) : 0);
  };
  const key = (ev) => {
    if (ev.key === 'Escape') { if (slide) return stopSlide(); close(); }
    if (ev.key === ' ' && images().length && kindOf(files[idx]) === 'image') { ev.preventDefault(); slide ? stopSlide() : startSlide(); }
    if (ev.key === 'ArrowLeft') step(-1);
    if (ev.key === 'ArrowRight') step(1);
  };
  addEventListener('keydown', key);
  const step = (d) => { const n = idx + d; if (n >= 0 && n < files.length) { saveVideo(); idx = n; draw(); } };
  function draw() {
    const e = files[idx];
    const parts = e.parts || [...S.path, e.name];
    const url = fileUrl(parts) + (bust[vpath(parts)] ? '?r=' + bust[vpath(parts)] : '');
    const k = kindOf(e);
    $('#vinfo', v)?.remove();
    let body;
    // 瀏覽器看不懂的格式（HEIC、RAW…）先顯示伺服器做的縮圖
    const webOk = WEB_IMG.has(ext(e.name)) || (isSafari() && ['heic', 'heif'].includes(ext(e.name)));
    const previewUrl = thumbUrl(parts, e.mtime);
    const largePreview = previewUrl + (previewUrl.includes('?') ? '&' : '?') + 'preview=1';
    if (k === 'image' && !webOk) body = `<img src="${esc(largePreview)}" alt=""><div class="viewer-note" style="position:absolute;bottom:12px;left:0;right:0;text-align:center;color:#aaa;font-size:13px">這個格式只能顯示預覽，下載後可看原圖</div>`;
    else if (k === 'image') body = `<img src="${esc(url)}" alt="" onerror="this.onerror=null;this.src='${esc(thumbUrl(parts, e.mtime))}'">`;
    else if (k === 'video') body = `<video src="${esc(url)}" controls autoplay playsinline></video>`;
    else if (k === 'audio') body = `<audio src="${esc(url)}" controls autoplay></audio>`;
    else body = `<iframe src="${esc(url)}"></iframe>`;
    v.innerHTML = `
      <div class="viewer-top"><button id="vx">${HDI18N.h("完成")}</button><div class="t">${esc(e.name)}${e.t ? `<div style="font-size:12px;color:#999;font-weight:400">${new Date(e.t * 1000).toLocaleString(HDI18N.lang, { dateStyle: 'medium', timeStyle: 'short' })}</div>` : ''}</div><span style="color:#888;font-size:13px">${idx + 1}/${files.length}</span></div>
      <div class="viewer-body">${body}
        ${idx > 0 ? `<button class="viewer-nav prev">${I.back}</button>` : ''}
        ${idx < files.length - 1 ? `<button class="viewer-nav next">${I.fwd}</button>` : ''}
      </div>
      <div class="viewer-bottom">
        <button id="vdl" title="${HDI18N.h("下載")}">${I.download}</button>
        ${k === 'image' ? `<button id="vzoom" title="${HDI18N.h("放大")}">${I.zoom}</button>` : ''}
        ${k==='image'?("<button id=\"vgps\" title=\""+HDI18N.h("照片拍攝位置")+"\" aria-label=\""+HDI18N.h("照片拍攝位置")+"\">📍</button>"):''}
        ${k === 'image' && images().length > 1 ? `<button id="vslide" title="投影片播放（空白鍵）">${I.play}</button>` : ''}
        ${k === 'image' && canRotate(e) ? `<button id="vrl" title="向左轉">${I.rotL}</button><button id="vrr" title="向右轉">${I.rotR}</button>` : ''}
        ${(e.parts ? S.me.can_write : S.canWrite) ? `<button id="vqr" title="${HDI18N.h("QR Code 給別人下載")}">${I.qr}</button>` : ''}
        ${S.me.local && S.me.os === 'macos' ? `<button id="vad" title="AirDrop">${I.airdrop}</button>` : ''}
        ${canShareFiles() ? `<button id="vsh" title="${HDI18N.h("分享")}">${I.shareOut}</button>` : ''}
        <button id="vmore" title="${e.parts ? '在檔案中顯示' : (""+HDI18N.t("更多")+"")}">${e.parts ? I.folder.replace('class="fill"', '') : I.more}</button>
      </div>`;
    $('#vx', v).onclick = close;
    $('.prev', v) && ($('.prev', v).onclick = () => step(-1));
    $('.next', v) && ($('.next', v).onclick = () => step(1));
    $('#vdl', v).onclick = () => download(parts);
    if($('#vgps',v))$('#vgps',v).onclick=async()=>{
      try{
        const pos=await api('GET','/api/photos/location?path='+encodeURIComponent(vpath(parts)));
        if(!v.isConnected)return;
        if(pos.lat===null)return toast('原始照片沒有 GPS 位置資訊');
        const gps=$('#vgps',v);if(!gps)return;gps.title='拍攝位置 '+pos.lat.toFixed(5)+', '+pos.lon.toFixed(5);
        close(); actionSheet((""+HDI18N.t("照片拍攝位置")+" ")+pos.lat.toFixed(5)+', '+pos.lon.toFixed(5),[{label:'在 Google 地圖開啟（傳送此位置）',run:()=>openPhotoMap(pos.lat,pos.lon)}]);
      }catch(e){fail(e)}
    };
    $('#vslide', v) && ($('#vslide', v).onclick = () => (slide ? stopSlide() : startSlide()));
    if (slide) $('.viewer-body', v).onclick = stopSlide;
    const img = k === 'image' ? $('.viewer-body img', v) : null;
    if (img) {
      if (!webOk) img.onerror = () => { if (img.isConnected) img.replaceWith(photoFallback(e, () => download(parts), () => { close(); go('#/settings/media'); })); $('.viewer-note', v)?.remove(); };
      // 看細節：預覽圖換成更清楚的，好了才換上
      const sharpen = () => {
        if (webOk || img.dataset.hd) return;
        img.dataset.hd = '1';
        const hd = new Image();
        hd.onload = () => { if (img.isConnected && hd.naturalWidth > img.naturalWidth) { if (img.style.width) img.style.height = 'auto'; img.src = hd.src; } };
        hd.src = previewUrl + (previewUrl.includes('?') ? '&' : '?') + 'preview=2';
      };
      const zoom = (x, y) => {
        const box = $('.viewer-body', v);
        if (slide || !img.isConnected || !img.naturalWidth) return;
        // 先量畫面上的大小，加上 zoomed 之後就變成原圖大小了
        const r = img.getBoundingClientRect(), b = box.getBoundingClientRect(), n = 2.5;
        if (box.classList.toggle('zoomed')) {
          const fx = x === undefined ? .5 : (x - r.left) / r.width, fy = y === undefined ? .5 : (y - r.top) / r.height;
          img.style.width = r.width * n + 'px';
          box.scrollTo(fx * r.width * n - b.width / 2, fy * r.height * n - b.height / 2);
          sharpen();
        } else img.style.width = '';
      };
      img.ondblclick = (ev) => zoom(ev.clientX, ev.clientY);
      $('#vzoom', v).onclick = () => zoom();
      onPinch = sharpen;
    } else onPinch = null;
    const rot = (cw) => async () => {
      try {
        await api('POST', '/api/rotate', { path: vpath(parts), cw });
        rotated = true;
        bust[vpath(parts)] = Date.now();
        e.mtime = Math.floor(Date.now() / 1000);
        draw();
      } catch (err) { fail(err); }
    };
    $('#vrl', v) && ($('#vrl', v).onclick = rot(false));
    $('#vrr', v) && ($('#vrr', v).onclick = rot(true));
    // 影片：接著上次看到的地方
    const vid = $('video', v);
    if (vid) {
      vid.addEventListener('error', () => {
        if (!vid.isConnected) return;
        const panel = document.createElement('div');
        panel.className = 'media-fallback';
        const info = document.createElement('p');
        info.textContent = '此瀏覽器無法解碼這部影片。可下載原檔，使用裝置上的播放器觀看。';
        const link = document.createElement('button');
        link.textContent = '下載原始影片';
        link.onclick = () => download(parts);
        panel.append(info, link);
        vid.replaceWith(panel);
      }, { once: true });
      const rkey = vpath(parts);
      const at = Resume.get(rkey);
      if (at) vid.addEventListener('loadedmetadata', () => { if (at < vid.duration - 15) { vid.currentTime = at; toast(`從 ${fmtTime(at)} 繼續播放`); } }, { once: true });
      let last = 0;
      vid.addEventListener('timeupdate', () => { if (Date.now() - last > 5000) { last = Date.now(); saveVideo(); } });
      vid.addEventListener('ended', () => Resume.set(rkey, 0));
    }
    $('#vqr', v) && ($('#vqr', v).onclick = () => { close(); fileQr(parts); });
    $('#vad', v) && ($('#vad', v).onclick = () => airdrop([vpath(parts)]));
    $('#vsh', v) && ($('#vsh', v).onclick = () => shareFiles([e]));
    $('#vmore', v).onclick = () => {
      close();
      if (e.parts) goPath(e.parts.slice(0, -1)); // 相簿：跳到檔案所在的資料夾
      else itemSheet(e);
    };
    // 左右滑動切換
    let sx = null;
    const b = $('.viewer-body', v);
    b.addEventListener('touchstart', (t) => (sx = t.touches.length > 1 ? null : t.touches[0].clientX), { passive: true });
    b.addEventListener('touchend', (t) => {
      if (sx === null || pinched() || b.classList.contains('zoomed')) return (sx = null); // 放大時是在移動照片，不換張
      const dx = t.changedTouches[0].clientX - sx;
      if (Math.abs(dx) > 60) step(dx < 0 ? 1 : -1);
      sx = null;
    });
  }
  draw();
  if (opts.slideshow) startSlide();
}

/** 這台電腦做不出預覽時，說明原因，不要只留空白 */
function photoFallback(e, dl, setup) {
  const panel = document.createElement('div');
  panel.className = 'media-fallback';
  const add = (tag, text) => { const x = document.createElement(tag); x.textContent = text; panel.append(x); return x; };
  add('p', (""+HDI18N.t("這台電腦無法產生這張照片的預覽，可下載原檔觀看。")+""));
  add('button', (""+HDI18N.t("下載原檔")+"")).onclick = dl;
  if (S.me.admin && S.me.os !== 'macos' && ['heic', 'heif'].includes(ext(e.name))) {
    add('p', (""+HDI18N.t("想直接看 HEIC，可以在執行 HomeDrop 的電腦安裝免費的 FFmpeg。")+""));
    add('button', (""+HDI18N.t("看怎麼安裝")+"")).onclick = setup;
  }
  return panel;
}

/** 只有能改檔案的人、而且是 JPG / PNG 才能旋轉 */
const canRotate = (e) => (e.parts ? S.me.can_write : S.canWrite) && ['jpg', 'jpeg', 'png'].includes(ext(e.name));

/** 從資料夾選單開始投影片 */
function slideshowHere() {
  const imgs = visibleEntries().filter((e) => !e.dir && kindOf(e) === 'image');
  if (!imgs.length) return toast('這個資料夾沒有照片');
  viewer(imgs, imgs[0], { slideshow: true });
}

// ───────── 上傳 ─────────
const UP = { queue: [], active: 0, done: 0, failed: 0, bytes: 0, total: 0, started: 0, items: [] };
const MAX_PARALLEL = 3;

function enqueue(files, destParts) {
  if (!files.length) return;
  if (!UP.queue.length && !UP.active) Object.assign(UP, { done: 0, failed: 0, bytes: 0, total: 0, started: Date.now(), items: [], cancelled: false, skipped: 0, wire: 0 });
  for (const { file, rel } of files) {
    const it = { file, rel: rel || file.name, dest: vpath(destParts), loaded: 0, state: 'wait' };
    UP.items.push(it);
    UP.queue.push(it);
    UP.total += file.size;
  }
  $('#uploads').hidden = false;
  drawUploads();
  pump();
}

const SMALL = 256 * 1024;          // 256 KB 以下算小檔案
const BATCH_FILES = 100, BATCH_BYTES = 4 * 1024 * 1024;

function pump() {
  while (UP.active < MAX_PARALLEL && UP.queue.length) {
    const it = UP.queue.shift();
    let job;
    if (it.file.size <= SMALL) {
      // 把同一個目的地、接下來的小檔案一起打包，一次送出（減少來回次數）
      const group = [it];
      let bytes = it.file.size;
      for (let i = 0; i < UP.queue.length && group.length < BATCH_FILES; ) {
        const n = UP.queue[i];
        if (n.file.size <= SMALL && n.dest === it.dest && bytes + n.file.size <= BATCH_BYTES) {
          group.push(n); bytes += n.file.size; UP.queue.splice(i, 1);
        } else i++;
      }
      job = group.length > 1 ? uploadBatch(group) : uploadOne(it);
    } else job = uploadOne(it);
    UP.active++;
    job.finally(() => {
      UP.active--;
      drawUploads();
      if (!UP.active && !UP.queue.length) uploadsFinished();
      else pump();
    });
  }
}

const CHUNK = 8 * 1024 * 1024; // 每段 8 MB：斷線時最多重傳 8 MB

// 本身已壓縮的格式，再壓只浪費手機電力
const PRECOMPRESSED = new Set(('jpg jpeg png gif webp heic heif avif mp4 mov m4v mkv webm avi wmv flv 3gp mp3 m4a aac ogg opus flac ' +
  'zip rar 7z gz tgz bz2 xz zst dmg iso docx xlsx pptx pages numbers key apk ipa jar epub woff woff2').split(' '));
const canGzip = typeof CompressionStream === 'function';
const worthCompress = (file) => canGzip && file.size >= 2048 && !PRECOMPRESSED.has(ext(file.name));
const gzipBlob = (blob) => new Response(blob.stream().pipeThrough(new CompressionStream('gzip'))).blob();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** 由目的地、檔名、大小、修改時間算出固定 id，重新整理頁面後再傳同一個檔案也能接續 */
function uploadId(it) {
  const key = `${it.dest}|${it.rel}|${it.file.size}|${it.file.lastModified}`;
  const fnv = (seed) => {
    let h = seed >>> 0;
    for (let i = 0; i < key.length; i++) { h ^= key.charCodeAt(i); h = Math.imul(h, 16777619) >>> 0; }
    return h.toString(16).padStart(8, '0');
  };
  return fnv(2166136261) + fnv(0x9747b28c) + fnv(0x1b873593);
}

/** 連線停住時主動中斷並重試：手機換網路、鎖螢幕後，舊連線常常不會報錯，只是永遠不動 */
let lastStall = 0;
function watchStall(x, fileSize) {
  // 剛停過的話，其他舊連線多半也死了，等短一點就換下一條
  const normal = Date.now() - lastStall < 120000 ? 8 : 20;
  let idle = 0, sent = false, limit = normal;
  x.upload.addEventListener('progress', () => { idle = 0; limit = normal; });
  x.upload.addEventListener('load', () => { idle = 0; sent = true; });
  // 用「過了幾秒」計數而不是時鐘：畫面在背景時計時器會停，不會一回來就誤判
  const iv = setInterval(() => {
    // 傳完後伺服器要存檔、比對重複，大檔案多給一點時間
    if (++idle > (sent ? limit + 10 + fileSize / 20e6 : limit)) { x.stalled = true; lastStall = Date.now(); x.abort(); }
  }, 1000);
  const wake = () => { if (document.visibilityState === 'visible') { idle = 0; limit = 6; } };
  document.addEventListener('visibilitychange', wake);
  x.addEventListener('loadend', () => { clearInterval(iv); document.removeEventListener('visibilitychange', wake); });
}

/** 會逾時的 fetch：連線死掉時不會永遠等下去 */
function fetchT(url, opt = {}, ms = 10000) {
  const c = new AbortController();
  const t = setTimeout(() => c.abort(), ms);
  return fetch(url, { ...opt, signal: c.signal }).finally(() => clearTimeout(t));
}

/** 手機有時會收回選好的照片（例如 iCloud 照片），這時重試也沒用，要請使用者重選 */
async function unreadable(blob) {
  try { await blob.slice(0, 1).arrayBuffer(); await blob.slice(-1).arrayBuffer(); return false; } catch { return true; }
}

function sendChunk(it, q, blob, rawLen, gz) {
  return new Promise((resolve) => {
    const x = new XMLHttpRequest();
    it.xhr = x;
    x.open('PUT', '/api/upload?' + q);
    x.setRequestHeader('x-hd', '1');
    x.setRequestHeader('content-type', 'application/octet-stream');
    if (gz) x.setRequestHeader('x-hd-encoding', 'gzip');
    const base = it.offset;
    const scale = rawLen / (blob.size || 1); // 壓縮後傳的位元組 → 原始進度
    let sent = 0;
    x.upload.onprogress = (e) => { UP.wire += e.loaded - sent; sent = e.loaded; setLoaded(it, base + Math.min(rawLen, e.loaded * scale)); };
    x.onload = () => {
      let data = null;
      try { data = JSON.parse(x.responseText); } catch { /* 非 JSON */ }
      resolve({ status: x.status, data });
    };
    x.onerror = () => resolve({ status: 0 });
    x.ontimeout = () => resolve({ status: 0 });
    x.onabort = () => resolve({ status: x.stalled ? 0 : -1 });
    watchStall(x, it.file.size);
    x.send(blob);
  });
}

function setLoaded(it, n) {
  UP.bytes += n - it.loaded;
  it.loaded = n;
  throttleDraw();
}

async function uploadOne(it) {
  it.state = 'up';
  it.compress = worthCompress(it.file);
  it.id = uploadId(it);
  const size = it.file.size;
  const base = { path: it.dest, name: it.rel, id: it.id };
  // 先問伺服器已經收到多少（上次中斷的話從那裡接續）
  it.offset = 0;
  try {
    const r = await fetchT('/api/upload?' + new URLSearchParams(base));
    if (r.ok) it.offset = Math.min((await r.json()).offset || 0, size);
    else if (r.status === 401 || r.status === 403) {
      const d = await r.json().catch(() => ({}));
      return finish(it, 'err', d.error || '沒有權限');
    }
  } catch { /* 下面的重試會處理 */ }
  if (it.offset) { it.resumed = true; UP.skipped += it.offset; setLoaded(it, it.offset); }

  let tries = 0;
  for (;;) {
    if (UP.cancelled) return finish(it, 'err', (""+HDI18N.t("已取消")+""));
    const end = Math.min(it.offset + CHUNK, size);
    const q = new URLSearchParams({ ...base, offset: it.offset, total: size, mtime: String(it.file.lastModified || '') });
    const raw = it.file.slice(it.offset, end);
    let blob = raw, gz = false;
    if (it.compress) {
      // 先試著壓縮這一段；壓不到 9 成就放棄，這個檔案之後都直接傳
      try {
        const c = await gzipBlob(raw);
        if (c.size < raw.size * 0.9) { blob = c; gz = true; } else it.compress = false;
      } catch { it.compress = false; }
    }
    const { status, data } = await sendChunk(it, q, blob, raw.size, gz);
    if (status === -1) return finish(it, 'err', (""+HDI18N.t("已取消")+""));

    if (status >= 200 && status < 300) {
      tries = 0;
      if (it.state === 'retry') { it.state = 'up'; it.note = ''; }
      if (data?.done) { it.finalName = data.name; setLoaded(it, size); return finish(it, 'done'); }
      it.offset = data.offset;
      setLoaded(it, it.offset);
      continue;
    }
    if (status === 409 && data?.error === 'offset') {
      // 伺服器上的進度跟我們以為的不同，照伺服器的接續
      it.offset = data.offset;
      setLoaded(it, it.offset);
      continue;
    }
    // 4xx（409 忙碌除外）是不會因重試而改善的錯誤
    if (status >= 400 && status < 500 && status !== 409 && status !== 408 && status !== 429) {
      return finish(it, 'err', data?.error || (""+HDI18N.t("錯誤")+" ") + status);
    }
    // 網路中斷 / 伺服器重啟 / 忙碌：等一下再試
    if (status === 0) {
      if (await unreadable(raw)) return finish(it, 'err', (""+HDI18N.t("手機讀不到這個檔案，請重新選一次")+""));
      goOffline();
    }
    tries++;
    if (tries > 40) return finish(it, 'err', '重試太多次，請稍後再傳一次（會從中斷處接續）');
    it.state = 'retry';
    it.note = navigator.onLine === false ? (""+HDI18N.t("等待網路…")+"") : `重新連線中（第 ${tries} 次）`;
    drawUploads();
    await waitRetry(Math.min(30000, 1000 * 2 ** Math.min(tries - 1, 5)));
    // 重新問一次進度（中斷那段可能有一部分已寫入）
    try {
      const r = await fetchT('/api/upload?' + new URLSearchParams(base));
      if (r.ok) { it.offset = (await r.json()).offset || 0; setLoaded(it, it.offset); }
    } catch { /* 還沒恢復，下一輪再說 */ }
  }
}

/** 多個小檔案合成一個請求：[4 位元組長度][JSON 檔頭][內容]…，整包可 gzip */
async function uploadBatch(items) {
  const id = crypto.getRandomValues ? [...crypto.getRandomValues(new Uint8Array(12))].map((b) => b.toString(16).padStart(2, '0')).join('') : uploadId(items[0]);
  items.forEach((i) => (i.state = 'up'));
  const enc = new TextEncoder();
  const parts = [];
  let raw = 0, compressible = 0;
  for (const it of items) {
    const h = enc.encode(JSON.stringify({ name: it.rel, size: it.file.size, mtime: it.file.lastModified || null }));
    const len = new Uint8Array(4);
    new DataView(len.buffer).setUint32(0, h.length, true);
    parts.push(len, h, it.file);
    raw += it.file.size;
    if (worthCompress(it.file) || it.file.size < 2048) compressible += it.file.size;
  }
  let body = new Blob(parts), gz = false;
  if (canGzip && compressible > raw / 2) {
    try { const c = await gzipBlob(body); if (c.size < body.size * 0.9) { body = c; gz = true; } } catch { /* 直接傳 */ }
  }
  const byName = new Map(items.map((i) => [i.rel, i]));
  const setProgress = (frac) => items.forEach((i) => setLoaded(i, Math.round(i.file.size * frac)));

  for (let tries = 0; ; ) {
    if (UP.cancelled) { items.forEach((i) => finish(i, 'err', (""+HDI18N.t("已取消")+""))); return; }
    const res = await new Promise((resolve) => {
      const x = new XMLHttpRequest();
      items.forEach((i) => (i.xhr = x));
      x.open('PUT', '/api/upload-batch?' + new URLSearchParams({ path: items[0].dest, id }));
      x.setRequestHeader('x-hd', '1');
      x.setRequestHeader('content-type', 'application/octet-stream');
      if (gz) x.setRequestHeader('x-hd-encoding', 'gzip');
      let sent = 0;
      x.upload.onprogress = (e) => { UP.wire += e.loaded - sent; sent = e.loaded; setProgress(Math.min(0.99, e.loaded / (body.size || 1))); };
      x.onload = () => { let d = null; try { d = JSON.parse(x.responseText); } catch { /* 非 JSON */ } resolve({ status: x.status, data: d }); };
      x.onerror = x.ontimeout = () => resolve({ status: 0 });
      x.onabort = () => resolve({ status: x.stalled ? 0 : -1 });
      watchStall(x, raw);
      x.send(body);
    });
    if (res.status === -1) { items.forEach((i) => finish(i, 'err', (""+HDI18N.t("已取消")+""))); return; }
    if (res.status >= 200 && res.status < 300) {
      for (const d of res.data.done) { const i = byName.get(d.name); if (i && i.state !== 'done') { i.finalName = d.saved; setLoaded(i, i.file.size); finish(i, 'done'); } }
      for (const f of res.data.failed) { const i = byName.get(f.name); if (i && i.state !== 'done') finish(i, 'err', f.error); }
      items.filter((i) => i.state !== 'done' && i.state !== 'err').forEach((i) => finish(i, 'err', '伺服器沒有收到'));
      return;
    }
    if (res.status >= 400 && res.status < 500 && ![408, 409, 429].includes(res.status)) {
      items.forEach((i) => finish(i, 'err', res.data?.error || (""+HDI18N.t("錯誤")+" ") + res.status));
      return;
    }
    if (res.status === 0) goOffline();
    if (++tries > 40) { items.forEach((i) => finish(i, 'err', '重試太多次')); return; }
    const note = navigator.onLine === false ? (""+HDI18N.t("等待網路…")+"") : `重新連線中（第 ${tries} 次）`;
    items.forEach((i) => { i.state = 'retry'; i.note = note; });
    setProgress(0);
    drawUploads();
    await waitRetry(Math.min(30000, 1000 * 2 ** Math.min(tries - 1, 5)));
    items.forEach((i) => (i.state = 'up'));
  }
}

/** 等待指定時間；網路恢復（online 事件）或回到這個畫面時提早醒來 */
function waitRetry(ms) {
  return new Promise((res) => {
    const back = () => { if (document.visibilityState === 'visible') done(); };
    const done = () => { clearTimeout(t); removeEventListener('online', done); document.removeEventListener('visibilitychange', back); res(); };
    const t = setTimeout(done, ms);
    addEventListener('online', done);
    document.addEventListener('visibilitychange', back);
  });
}

function finish(it, state, err) {
  it.state = state;
  if (state === 'done') UP.done++;
  else { UP.failed++; it.err = err; }
}

let drawPending = false;
function throttleDraw() {
  if (drawPending) return;
  drawPending = true;
  setTimeout(() => { drawPending = false; drawUploads(); }, 250);
}

function drawUploads() {
  const pct = UP.total ? Math.min(100, (UP.bytes / UP.total) * 100) : 100;
  $('#upBar').style.width = pct + '%';
  const secs = (Date.now() - UP.started) / 1000;
  const speed = secs > 0.5 ? Math.max(0, UP.bytes - UP.skipped) / secs : 0;
  const busy = UP.active || UP.queue.length;
  const retrying = UP.items.some((i) => i.state === 'retry');
  $('#upTitle').textContent = busy ? (retrying ? (""+HDI18N.t("連線中斷，自動重試中…")+"") : `${HDI18N.t("上傳中")} ${UP.done}/${UP.items.length}`) : UP.failed ? `完成，${UP.failed} 個失敗` : `${HDI18N.t("已上傳")} ${UP.done} 個檔案`;
  const fresh = Math.max(0, UP.bytes - UP.skipped);
  const saved = fresh > 1e5 && UP.wire > 0 && UP.wire < fresh * 0.9 ? `・壓縮省下 ${Math.round((1 - UP.wire / fresh) * 100)}%` : '';
  $('#upSub').textContent = busy ? `${fmtSize(UP.bytes)} / ${fmtSize(UP.total)}${speed ? `・${fmtSize(speed)}/s` : ''}${saved}` : saved.replace('・', '');
  const shown = UP.items.filter((i) => i.state !== 'done').slice(0, 50).concat(UP.items.filter((i) => i.state === 'done').slice(-5));
  $('#upList').innerHTML = shown
    .map((i) => `<li class="${i.state}"><span class="n">${esc(i.rel)}</span><span class="s">${
      i.state === 'done' ? (i.resumed ? '✓ 已續傳' : '✓') : i.state === 'err' ? esc(i.err || '失敗') : i.state === 'retry' ? esc(i.note) : i.state === 'up' ? Math.round((i.loaded / (i.file.size || 1)) * 100) + '%' : '等待中'
    }</span></li>`)
    .join('');
  $('#upHint').hidden = !busy || !matchMedia('(pointer: coarse)').matches;
  $('#upToggle').textContent = busy ? (""+HDI18N.t("取消")+"") : (""+HDI18N.t("關閉")+"");
}

$('#upToggle').onclick = () => {
  if (UP.active || UP.queue.length) {
    UP.cancelled = true;
    UP.queue.length = 0;
    UP.items.forEach((i) => i.xhr && (i.state === 'up' || i.state === 'retry') && i.xhr.abort());
  } else $('#uploads').hidden = true;
};

function uploadsFinished() {
  toast(UP.failed ? `${UP.failed} 個檔案上傳失敗` : `${HDI18N.t("已上傳")} ${UP.done} 個檔案`, !!UP.failed);
  if (S.tab === 'files' && S.path.length) renderFiles();
  if (!UP.failed) setTimeout(() => { if (!UP.active && !UP.queue.length) $('#uploads').hidden = true; }, 4000);
}

$('#pickFiles').onchange = (e) => {
  enqueue([...e.target.files].map((f) => ({ file: f })), S.path);
  e.target.value = '';
};
$('#pickDir').onchange = (e) => {
  if (!e.target.files.length) return toast((""+HDI18N.t("這個資料夾裡沒有檔案")+""), true);
  enqueue([...e.target.files].map((f) => ({ file: f, rel: f.webkitRelativePath || f.name })), S.path);
  e.target.value = '';
};

// 拖拉（支援整個資料夾）
let dragDepth = 0;
const canDropHere = () => S.tab === 'files' && S.path.length > 0 && S.canUpload;
addEventListener('dragenter', (e) => {
  if (!e.dataTransfer?.types?.includes('Files')) return;
  e.preventDefault();
  dragDepth++;
  if (canDropHere()) {
    $('#dropTarget').textContent = '到「' + S.path[S.path.length - 1] + '」';
    $('#dropOverlay').classList.add('on');
  }
});
addEventListener('dragover', (e) => { if (e.dataTransfer?.types?.includes('Files')) { e.preventDefault(); e.dataTransfer.dropEffect = canDropHere() ? 'copy' : 'none'; } });
addEventListener('dragleave', () => { if (--dragDepth <= 0) { dragDepth = 0; $('#dropOverlay').classList.remove('on'); } });
addEventListener('drop', async (e) => {
  e.preventDefault();
  dragDepth = 0;
  $('#dropOverlay').classList.remove('on');
  if (!canDropHere()) return toast(S.path.length ? '你沒有上傳權限' : '請先進入一個資料夾', true);
  const dest = [...S.path];
  const items = [...(e.dataTransfer.items || [])];
  const entries = items.map((i) => i.webkitGetAsEntry?.()).filter(Boolean);
  if (!entries.length) return enqueue([...e.dataTransfer.files].map((f) => ({ file: f })), dest);
  const out = [];
  await Promise.all(entries.map((en) => walk(en, '', out)));
  enqueue(out, dest);
});

async function walk(entry, prefix, out) {
  if (entry.isFile) {
    const file = await new Promise((res, rej) => entry.file(res, rej)).catch(() => null);
    if (file && !/^(\.DS_Store|Thumbs\.db|desktop\.ini)$/i.test(file.name)) out.push({ file, rel: prefix + file.name });
  } else if (entry.isDirectory) {
    const reader = entry.createReader();
    let batch;
    do {
      batch = await new Promise((res) => reader.readEntries(res, () => res([])));
      await Promise.all(batch.map((c) => walk(c, prefix + entry.name + '/', out)));
    } while (batch.length);
  }
}

// 貼上圖片/檔案（Ctrl/⌘+V）
addEventListener('paste', (e) => {
  if (!canDropHere() || e.target.closest?.('input,textarea')) return;
  const files = [...(e.clipboardData?.files || [])];
  if (files.length) enqueue(files.map((f) => ({ file: f, rel: f.name === 'image.png' ? `貼上 ${new Date().toISOString().slice(0, 19).replace(/[T:]/g, '-')}.png` : f.name })), S.path);
});

addEventListener('beforeunload', (e) => { if (UP.active || UP.queue.length) { e.preventDefault(); e.returnValue = ''; } });

// ───────── 連線頁 ─────────
let connectTimer = null;
let connectSig = '';
let wanIp = ''; // 查過的外網 IP，重新整理就清掉

async function renderConnect(silent) {
  if (!silent) {
    setNav({ title: (""+HDI18N.t("連線")+"") });
    if (!S.me.signed_in && !S.me.guest) return showLogin();
    view().innerHTML = '<div class="spinner"></div>';
  }
  let info;
  try { info = await api('GET', '/api/info'); } catch (e) { return silent ? undefined : fail(e); }
  if (S.tab !== 'connect') return;
  const sig = info.primary + '|' + info.urls.join(',');
  if (silent) {
    if (sig === connectSig) return;
    toast('網址已變更，QR Code 已更新');
  }
  connectSig = sig;
  // 每 10 秒檢查一次：IP 變了就自動更新 QR Code
  clearInterval(connectTimer);
  connectTimer = setInterval(() => (S.tab === 'connect' ? renderConnect(true) : clearInterval(connectTimer)), 10000);

  const scroll = scrollY;
  const main = info.primary || info.urls[0] || location.origin;
  const dav = (u) => u + '/dav';
  const isMac = /Mac/.test(navigator.platform) && !isMobile();
  const best = info.nics[0];
  const copyIc = (n) => I.copy.replace('<svg', `<svg width="${n}" height="${n}"`);
  view().innerHTML = `
    <div class="qr-card">
      ${info.wifi ? `<div class="wifi-badge">${I.wifi}${esc(info.wifi)}</div>` : ''}
      <div><img src="/api/qr?text=${encodeURIComponent(main)}" alt="QR Code"></div>
      <div class="url">${esc(main)}</div>
      <div class="hint">${info.wifi ? `手機連上「${esc(info.wifi)}」Wi-Fi 後，` : '手機連上同一個 Wi-Fi 後，'}<br>用相機掃描 QR Code 即可開啟</div>
      ${S.me.admin ? `
        <div class="segmented" id="qrMode" style="max-width:300px;margin:16px auto 0">
          <button data-m="ip" class="${info.prefer_mdns ? '' : 'on'}">用 IP</button>
          <button data-m="mdns" class="${info.prefer_mdns ? 'on' : ''}">用名稱 .local</button>
        </div>` : ''}
      ${S.me.admin ? `<div class="hint" style="margin-top:8px;font-size:13px">${info.prefer_mdns ? '用名稱：IP 變了也能連。iPhone、Mac、Windows 都支援；少數 Android 手機不支援，連不上請改用 IP。' : '用 IP：所有手機都能連，但電腦 IP 變了要重新掃描。'}</div>` : ''}
    </div>

    ${info.https && info.ca_url ? `
    <div class="section-title">第一次用的裝置：先設定安全連線</div>
    <div class="group" style="padding:14px 16px;display:flex;gap:16px;align-items:center">
      <img src="/api/qr?text=${encodeURIComponent(info.ca_url)}" alt="" style="width:110px;height:110px;border-radius:8px;background:#fff;padding:3px;flex:none">
      <div style="font-size:15px;line-height:1.55">已開啟安全連線（HTTPS）。新的手機或電腦請<b>先掃這個 QR Code</b>，照畫面安裝一次信任，再掃上面的 QR Code。<div class="sub" style="margin-top:4px;word-break:break-all">${esc(info.ca_url)}</div></div>
    </div>` : ''}
    <div class="section-title">這台電腦的網址</div>
    <div class="group">
      ${info.nics.map((n) => `<button class="row has-icon" data-copy="${esc(n.url)}"><span class="ic ${n.kind === 'Wi-Fi' ? 'ic-blue' : n.kind === '有線網路' ? 'ic-green' : 'ic-gray'}">${n.kind === 'Wi-Fi' ? I.wifi : I.globe}</span><div class="grow"><div class="name mono" style="background:none;padding:0">${esc(n.url)}</div><div class="sub">${esc(n.kind)}${n.default_route ? '・目前上網用這個' : ''}</div></div><span class="value">${copyIc(18)}</span></button>`).join('')}
      <button class="row has-icon" data-copy="${esc(info.mdns)}"><span class="ic ic-teal">${I.tag}</span><div class="grow"><div class="name">${esc(info.mdns)}</div><div class="sub">名稱網址：IP 變了也能用</div></div><span class="value">${copyIc(18)}</span></button>
      ${S.me.admin && best ? `<button class="row has-icon" id="fixAddr"><span class="ic ic-orange">${I.lock}</span><div class="grow"><div class="name">讓網址永遠不變（建議）</div><div class="sub">在路由器幫這台電腦保留 ${esc(best.ip)}</div></div>${I.chev}</button>` : ''}
    </div>
    <div class="section-foot">連不上？確認兩台裝置在同一個 Wi-Fi，並且電腦的防火牆允許 HomeDrop。已自動略過 VPN 與虛擬網卡。</div>

    <div class="section-title">出門在外也能連（Tailscale）</div>
    ${info.tailscale?.url ? `
    <div class="group" style="padding:14px 16px;display:flex;gap:16px;align-items:center">
      <img src="/api/qr?text=${encodeURIComponent(info.tailscale.url)}" alt="" style="width:120px;height:120px;border-radius:8px;background:#fff;padding:3px;flex:none">
      <div style="font-size:15px;line-height:1.55;min-width:0">✅ 已連上 Tailscale。手機開著 Tailscale，<b>在外面用行動網路也能掃這個 QR Code</b> 打開 HomeDrop。
        <div class="sub mono" style="margin-top:6px;word-break:break-all;background:none;padding:0">${esc(info.tailscale.url)}</div>
        ${info.tailscale.dns_url ? `<div class="sub mono" style="word-break:break-all;background:none;padding:0">${esc(info.tailscale.dns_url)}</div>` : ''}
      </div>
    </div>
    <div class="group"><button class="row action" id="tsCopy" style="justify-content:center">${copyIc(20)} 複製外網網址</button></div>
    <div class="section-foot">只有登入同一個 Tailscale 帳號的裝置連得到，其他人看不到。連線已經由 Tailscale 加密，Finder／檔案總管也可以用這個網址加上 /dav 連線。</div>`
    : `
    <div class="group">
      <button class="row has-icon" id="tsHow"><span class="ic ic-indigo">${I.globe}</span><div class="grow">${info.tailscale?.installed ? 'Tailscale 已安裝，但還沒登入或沒開啟' : '在外面也想打開家裡的 HomeDrop？'}<div class="sub">${info.tailscale?.installed ? '打開 Tailscale 並登入，這裡就會出現外網網址' : '用免費的 Tailscale，3 分鐘設定好'}</div></div>${I.chev}</button>
    </div>`}

    ${S.me.admin ? `
    <div class="section-title">${HDI18N.h("外網 IP")}</div>
    <div class="group" id="wan"></div>
    <div class="section-foot">${HDI18N.h("按了才查，會連到 Amazon 的查 IP 網站，對方會看到你的外網 IP。查得到不代表外面連得進來；要在外面用，建議用上面的 Tailscale。開著 VPN 時，查到的是 VPN 的 IP。")}</div>` : ''}

    <div class="section-title">附近的 HomeDrop</div>
    <div class="group" id="nearby"><div class="row"><div class="grow sub">尋找中…</div></div></div>
    <div class="section-foot">同一個網路裡、其他裝了 HomeDrop 的電腦。點一下就能打開它的檔案（要用那台的帳號登入）。</div>

    <div class="section-title">用 Finder 直接開啟（Mac）</div>
    <div class="group">
      <ol class="steps">
        <li>在 Finder 按 <kbd>⌘</kbd> <kbd>K</kbd>（前往 → 連接伺服器）</li>
        <li>輸入 <code>${esc(dav(main))}</code></li>
        <li>按「連接」，輸入帳號密碼（訪客選「訪客」）</li>
      </ol>
      <button class="row action" data-copy="${esc(dav(main))}">${I.copy.replace('<svg', '<svg width="20" height="20"')} 複製伺服器位址</button>
    </div>
    <div class="section-foot">連上後就像 USB 隨身碟：可直接拖拉、用任何 App 開啟，左側欄會一直出現。</div>

    <div class="section-title">用檔案總管直接開啟（Windows）</div>
    <div class="group">
      <ol class="steps">
        <li>開啟「本機」→ 上方「⋯」→「連線網路磁碟機」</li>
        <li>資料夾輸入 <code>${esc(dav(main))}</code></li>
        <li>勾選「使用其他認證連線」→ 完成 → 輸入帳號密碼</li>
      </ol>
      <a class="row action" href="/api/windows-webdav.reg" download style="text-decoration:none">${I.download.replace('<svg', '<svg width="20" height="20"')} 下載 Windows 相容性修正檔</a>
    </div>
    <div class="section-foot">Windows 預設不允許 http 帳密登入，且單檔限 50 MB。下載修正檔並雙擊匯入，再重新開機一次即可（只需做一次）。使用訪客模式則不需要。</div>

    <div class="section-title">手機（iPhone / Android）</div>
    <div class="group">
      <ol class="steps">
        <li>掃描上方 QR Code 開啟</li>
        <li>iPhone：Safari 點「分享」→「加入主畫面」，就會變成一個 App 圖示</li>
        <li>上傳：點右上角 ⊕ 可選照片、影片或檔案</li>
        <li>要 AirDrop 給別人：先在手機下載檔案，在預覽畫面點分享 → AirDrop</li>
      </ol>
    </div>
    ${isMac || S.me.os === 'macos' ? `<div class="section-foot">在伺服器這台 Mac 上開啟時，每個檔案的選單都有「用 AirDrop 傳送」。</div>` : ''}
  `;
  view().querySelectorAll('[data-copy]').forEach((b) => (b.onclick = () => copyText(b.dataset.copy)));
  view().querySelectorAll('#qrMode button').forEach((b) => (b.onclick = async () => {
    try {
      await api('POST', '/api/admin/settings', { prefer_mdns: b.dataset.m === 'mdns' });
      connectSig = '';
      renderConnect();
    } catch (e) { fail(e); }
  }));
  const fx = $('#fixAddr');
  if (fx) fx.onclick = () => fixedAddressSheet(info);
  if ($('#tsCopy')) $('#tsCopy').onclick = () => copyText(info.tailscale.url);
  if ($('#tsHow')) $('#tsHow').onclick = tailscaleGuide;
  if ($('#wan')) drawWan();
  loadNearby();
  if (silent) scrollTo(0, scroll);
}

function drawWan() {
  const box = $('#wan');
  const copy = I.copy.replace('<svg', '<svg width="18" height="18"');
  box.innerHTML = `
    ${wanIp ? `<button class="row has-icon" id="wanCopy"><span class="ic ic-indigo">${I.globe}</span><div class="grow"><div class="name mono" style="background:none;padding:0">${esc(wanIp)}</div><div class="sub">${HDI18N.h("這台電腦上網時用的 IP")}</div></div><span class="value">${copy}</span></button>` : ''}
    <button class="row action" id="wanGo" style="justify-content:center">${wanIp ? (""+HDI18N.t("重新查詢")+"") : (""+HDI18N.t("查詢外網 IP")+"")}</button>`;
  if (wanIp) $('#wanCopy').onclick = () => copyText(wanIp);
  const go = $('#wanGo');
  go.onclick = async () => {
    go.disabled = true;
    go.textContent = (""+HDI18N.t("查詢中…")+"");
    try { wanIp = (await api('POST', '/api/admin/wan-ip')).ip; } catch (e) { wanIp = ''; fail(e); }
    if ($('#wan')) drawWan();
  };
}

function tailscaleGuide() {
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>出門在外也能連</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body">
      <div class="section-foot" style="font-size:15px;line-height:1.6;margin-top:4px">
        Tailscale 是免費的私人網路工具：你的手機、電腦登入同一個帳號後，不管在哪裡都像在同一個 Wi-Fi，<b>其他人連不進來</b>，也不用設定路由器。
      </div>
      <div class="group" style="padding:12px 16px;font-size:15px;line-height:1.8">
        <b>1.</b> 在<b>${HDI18N.h("這台電腦")}</b>安裝 Tailscale：<a class="link" href="https://tailscale.com/download" target="_blank" rel="noopener">tailscale.com/download</a>，用 Google、Apple 或 Microsoft 帳號登入<br>
        <b>2.</b> 在<b>手機</b>從 App Store／Google Play 安裝「Tailscale」，登入<b>同一個帳號</b><br>
        <b>3.</b> 回到這一頁，會出現「出門在外」的 QR Code，用手機掃描就好<br>
        <b>4.</b> 之後在外面，只要手機的 Tailscale 開著，就能打開這個網址
      </div>
      <div class="section-foot">個人使用免費（最多 3 位使用者、100 台裝置，以 Tailscale 官網為準）。HomeDrop 不會經手你的 Tailscale 帳號。家人要用，可以在 Tailscale 裡把裝置分享給他們。電腦要開著，建議打開「設定 → 一直保持喚醒」。</div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
}

async function loadNearby() {
  const box = $('#nearby');
  if (!box) return;
  let d;
  try { d = await api('GET', '/api/nearby'); } catch { box.innerHTML = '<div class="row"><div class="grow sub">找不到（可能被防火牆擋住）</div></div>'; return; }
  if (!$('#nearby')) return;
  box.innerHTML = d.items.length
    ? d.items.map((n) => `<a class="row has-icon" href="${esc(n.url)}" target="_blank" rel="noopener" style="text-decoration:none;color:inherit"><span class="ic ic-indigo">${I.laptop}</span><div class="grow"><div class="name">${esc(n.name)}</div><div class="sub">${esc(n.url.replace(/^https?:\/\//, ''))}${n.version ? '・v' + esc(n.version) : ''}</div></div>${I.chev}</a>`).join('')
    : '<div class="row"><div class="grow sub">附近沒有其他 HomeDrop</div></div>';
}

/** 教學：在路由器保留 IP（DHCP 保留），讓網址永遠不變 */
function fixedAddressSheet(info) {
  const n = info.nics[0];
  const mac = n.mac || '（讀不到，請到路由器的「已連線裝置」清單找這台電腦）';
  const isWin = info.os === 'windows';
  const privHint = n.private_mac ? `
    <div class="group" style="margin-top:14px;padding:12px 16px;background:color-mix(in srgb, var(--orange) 14%, var(--card));font-size:14px;line-height:1.55">
      <b>⚠ 這台電腦正在用「隨機（私人）MAC 位址」</b><br>
      ${isWin
        ? ("請到「設定 → 網路和網際網路 → Wi-Fi → 這個網路的內容」，把「隨機硬體位址」設為<b>"+HDI18N.h("關閉")+"</b>，否則位址會變，路由器保留會失效。")
        : '請到「系統設定 → Wi-Fi → 目前網路旁的 (i) → 私人 Wi-Fi 位址」選<b>「固定」</b>（不要選「輪換」），否則位址會變，路由器保留會失效。'}
      改完後回到這頁，MAC 位址可能會不一樣，請以這頁顯示的為準。
    </div>` : '';
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>讓網址永遠不變</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body">
      <div class="section-foot" style="margin:4px 4px 12px;font-size:14px">在路由器裡把目前的 IP「保留」給這台電腦，之後重開機、換時間連線，IP 都不會變。只要設定一次。</div>
      <div class="group">
        <button class="row" data-copy="${esc(n.mac || '')}"><div class="grow">MAC 位址<div class="sub mono" style="background:none;padding:0">${esc(mac)}</div></div><span class="value">${I.copy.replace('<svg', '<svg width="18" height="18"')}</span></button>
        <button class="row" data-copy="${esc(n.ip)}"><div class="grow">要保留的 IP<div class="sub mono" style="background:none;padding:0">${esc(n.ip)}</div></div><span class="value">${I.copy.replace('<svg', '<svg width="18" height="18"')}</span></button>
        <div class="row"><div class="grow">網卡</div><span class="value">${esc(n.kind)}（${esc(n.name)}）</span></div>
      </div>
      ${privHint}
      <div class="section-title">${HDI18N.h("步驟")}</div>
      <div class="group">
        <ol class="steps">
          <li>用瀏覽器打開路由器後台（通常是 ${[...new Set([n.ip.split('.').slice(0, 3).join('.') + '.1', '192.168.1.1', '192.168.0.1'])].map((a) => `<code>${esc(a)}</code>`).join('、')}，帳密常印在路由器底部）</li>
          <li>找到 <b>DHCP</b> 設定裡的「保留 / 靜態分配 / 手動指定 IP」</li>
          <li>新增一筆：貼上上面的 <b>MAC 位址</b> 和 <b>IP</b>，儲存</li>
          <li>完成！之後這台電腦每次都會拿到 ${esc(n.ip)}</li>
        </ol>
      </div>
      <div class="section-title">常見路由器的位置（名稱可能略有不同）</div>
      <div class="group" style="font-size:14px">
        <div class="row"><div class="grow">華碩 ASUS<div class="sub">區域網路（LAN）→ DHCP 伺服器 → 手動指定 IP</div></div></div>
        <div class="row"><div class="grow">TP-Link<div class="sub">進階 → 網路 → DHCP 伺服器 → 位址保留</div></div></div>
        <div class="row"><div class="grow">TP-Link Deco / 小米 / Google 等 App 管理的路由器<div class="sub">在 App 裡點這台電腦 → 保留 IP / 固定 IP</div></div></div>
        <div class="row"><div class="grow">D-Link / Netgear<div class="sub">網路設定（LAN Setup）→ DHCP 保留（Address Reservation）</div></div></div>
        <div class="row"><div class="grow">中華電信 / 第四台數據機<div class="sub">進階設定 → 區域網路 → DHCP → 靜態分配</div></div></div>
      </div>
      <div class="section-foot">找不到這個設定也沒關係：把上方 QR Code 切到「用名稱」，iPhone、Mac、Windows 一樣不怕 IP 變動。</div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  sh.querySelectorAll('[data-copy]').forEach((b) => (b.onclick = () => b.dataset.copy && copyText(b.dataset.copy)));
}

// ───────── 設定頁 ─────────
const ROLE_NAMES = { admin: (""+HDI18N.t("管理員")+""), editor: (""+HDI18N.t("可編輯")+""), viewer: (""+HDI18N.t("唯讀")+"") };
const ROLE_DESC = { admin: '可管理帳號與設定', editor: '可上傳、改名、刪除', viewer: '只能瀏覽與下載' };

async function renderSettings() {
  setNav({ title: (""+HDI18N.t("設定")+"") });
  if (!S.me.signed_in && !S.me.guest) return showLogin();
  if (!S.me.admin) return renderAccountOnly();
  view().innerHTML = '<div class="spinner"></div>';
  let A;
  try { A = await api('GET', '/api/admin'); } catch (e) { return fail(e); }
  const local = S.me.local;
  view().innerHTML = `
    ${!S.me.signed_in || S.me.local ? '' : ''}
    <div class="section-title">HomeDrop Pro</div>
    <div class="group">
      ${S.me.pro
        ? `<button class="row has-icon" id="proInfo"><span class="ic" style="background:linear-gradient(135deg,#ff9f0a,#ff375f)">${I.select}</span><div class="grow">${HDI18N.h("Pro 已啟用")} ${PRO}<div class="sub" id="proSub">${HDI18N.h("感謝支持！")}</div></div>${I.chev}</button>`
        : `<button class="row has-icon" id="proUp"><span class="ic" style="background:linear-gradient(135deg,#ff9f0a,#ff375f)">${I.select}</span><div class="grow">${HDI18N.h("升級 Pro")}<div class="sub">${HDI18N.h("分享連結加密碼、限制下載次數、下載通知")}</div></div>${I.chev}</button>`}
    </div>

    <div class="section-title">${HDI18N.h("一般")}</div>
    <div class="group">
      <button class="row has-icon" id="sName"><span class="ic ic-blue">${I.tag}</span><div class="grow">${HDI18N.h("名稱")}</div><span class="value">${esc(A.name)}</span>${I.chev}</button>
      <div class="row has-icon"><span class="ic ic-green">${I.power}</span><div class="grow">${HDI18N.h("開機時自動啟動")}<div class="sub">${local ? (""+HDI18N.t("登入電腦後在背景執行")+"") : (""+HDI18N.t("只能在伺服器那台電腦上設定")+"")}</div></div>${sw('sAuto', A.autostart, !local)}</div>
      <div class="row has-icon"><span class="ic ic-teal">${I.power}</span><div class="grow">${HDI18N.h("傳輸中不睡眠")}<div class="sub">${A.transferring ? '目前有傳輸進行中' : (""+HDI18N.t("有檔案在傳時，電腦不會進入睡眠")+"")}</div></div>${sw('sSleep', A.prevent_sleep)}</div>
      <div class="row has-icon"><span class="ic ic-orange">${I.power}</span><div class="grow">${HDI18N.h("一直保持喚醒")}<div class="sub">${HDI18N.h("當家用 NAS 用：電腦不睡眠，家人隨時連得到（螢幕照樣會關）")}</div></div>${sw('sAwake', A.always_awake)}</div>
      <div class="row has-icon"><span class="ic ic-gray">${I.eye}</span><div class="grow">${HDI18N.h("隱藏系統檔")}<div class="sub">.DS_Store、Thumbs.db 等</div></div>${sw('sHide', A.hide_system_files)}</div>
      <div class="row has-icon"><span class="ic ic-indigo">${I.mac}</span><div class="grow">${HDI18N.h("本機免登入")}<div class="sub">${HDI18N.h("在這台電腦上開啟時自動是管理員")}</div></div>${sw('sLocal', A.local_admin)}</div>
    </div>

    <div class="section-title">${HDI18N.h("訪客（Guest）")}</div>
    <div class="group">
      <div class="row has-icon"><span class="ic ic-orange">${I.users}</span><div class="grow">${HDI18N.h("允許訪客")}<div class="sub">${HDI18N.h("不用帳號就能瀏覽、下載")}</div></div>${sw('gOn', A.guest.enabled)}</div>
      <div class="row has-icon"><span class="ic ic-pink">${I.upload}</span><div class="grow">${HDI18N.h("訪客可以上傳")}<div class="sub">${HDI18N.h("只能新增，不能刪除或改名")}</div></div>${sw('gUp', A.guest.upload, !A.guest.enabled)}</div>
      <button class="row has-icon" id="gMax"><span class="ic ic-indigo">${I.phone}</span><div class="grow">${HDI18N.h("訪客同時裝置上限")}</div><span class="value">${A.guest_max_devices ? A.guest_max_devices + ' 台' : (""+HDI18N.t("不限")+"")}</span>${I.chev}</button>
      <button class="row has-icon" id="gSpeed"><span class="ic ic-teal">${I.download}</span><div class="grow">${HDI18N.h("訪客速度上限")}<div class="sub">${HDI18N.h("每台裝置，上傳下載共用")}</div></div><span class="value">${A.guest_speed_mbps ? A.guest_speed_mbps + ' MB/s' : (""+HDI18N.t("不限")+"")}</span>${I.chev}</button>
    </div>
    <div class="section-foot">每個分享資料夾可個別設定訪客看不看得到。限制只套用在訪客，登入的帳號不受影響。</div>

    <div class="section-title">${HDI18N.h("安全連線（HTTPS）")}</div>
    <div class="group">
      <div class="row has-icon"><span class="ic ic-green">${I.lock}</span><div class="grow">${HDI18N.h("開啟安全連線")}<div class="sub">${A.https ? (A.https_running ? `已開啟・連接埠 ${A.https_port}` : '⚠ 無法啟動，請看診斷紀錄') : '傳輸加密；每台裝置要先安裝一次信任'}</div></div>${sw('sHttps', A.https)}</div>
      ${A.https && S.me.local ? `<button class="row action" id="trustHere">${I.lock.replace('<svg', '<svg width="20" height="20"')} 讓這台電腦信任</button>` : ''}
      ${A.https ? `<button class="row action" data-go="#/connect">${I.phone.replace('<svg', '<svg width="20" height="20"')} ${HDI18N.h("其他裝置怎麼設定（到「連線」頁掃 QR Code）")}</button>` : ''}
    </div>
    <div class="section-foot">${A.https ? '開啟後，區網用 http 連進來會自動轉到 https。這台電腦上的 App 視窗不受影響。' : '在家用網路用一般連線就可以；在公司或公共場所建議開啟。'}</div>

    <div class="section-title">${HDI18N.h("管理")}</div>
    <div class="group">
      <button class="row has-icon" data-go="#/settings/devices"><span class="ic ic-green">${I.phone}</span><div class="grow">${HDI18N.h("連線中的裝置")}<div class="sub">誰連進來、正在傳什麼、封鎖</div></div>${I.chev}</button>
      <button class="row has-icon" data-go="#/settings/activity"><span class="ic ic-blue">${I.list}</span><div class="grow">${HDI18N.h("活動紀錄")}<div class="sub">上傳、刪除、還原、登入…</div></div>${I.chev}</button>
      <button class="row has-icon" data-go="#/settings/backup"><span class="ic ic-pink">${I.phone}</span><div class="grow">${HDI18N.h("手機自動備份")}<div class="sub">${HDI18N.h("照片影片自動存到這台電腦")}</div></div>${I.chev}</button>
      ${S.me.local && S.me.admin ? `<button class="row has-icon" data-go="#/cloud"><span class="ic ic-blue">${I.drive}</span><div class="grow">Google Drive<div class="sub">原生連線・本機掛載・免費版可用</div></div>${I.chev}</button>` : ''}
      ${S.me.admin ? `<button class="row has-icon" data-go="#/settings/drives"><span class="ic ic-indigo">${I.drive}</span><div class="grow">${HDI18N.h("外接硬碟自動備份")} ${PRO}<div class="sub">插上硬碟就自動備份，保留舊版本</div></div>${I.chev}</button>` : ''}
      ${S.me.admin ? `<button class="row has-icon" data-go="#/settings/sync"><span class="ic ic-indigo">${I.sync}</span><div class="grow">${HDI18N.h("多台電腦同步")} ${PRO}<div class="sub">家裡、公司的電腦，資料夾自動保持一樣</div></div>${I.chev}</button>` : ''}
      ${S.me.local && S.me.admin && ['windows', 'macos'].includes(S.me.os) ? `<button class="row has-icon" data-go="#/settings/puff"><span class="ic ic-teal">${I.upload}</span><div class="grow">${HDI18N.h("桌面小雲朵")}<div class="sub">${HDI18N.h("把檔案拖到雲朵上就放進來")}</div></div>${I.chev}</button>` : ''}
      <button class="row has-icon" data-go="#/settings/links"><span class="ic ic-teal">${I.shareOut}</span><div class="grow">${HDI18N.h("分享與收件連結")}<div class="sub">${HDI18N.h("免登入的相簿連結、讓別人傳檔給你")}</div></div>${I.chev}</button>
      <button class="row has-icon" data-go="#/settings/storage"><span class="ic ic-orange">${I.drive}</span><div class="grow">${HDI18N.h("硬碟空間")}<div class="sub">${HDI18N.h("哪個資料夾最佔空間、快滿時提醒")}</div></div>${I.chev}</button>
      ${S.me.admin ? `<button class="row has-icon" data-go="#/settings/media"><span class="ic ic-pink">${I.play}</span><div class="grow">${HDI18N.h("影音解碼")}<div class="sub">${HDI18N.h("HEIC 照片與影片縮圖")}</div></div>${I.chev}</button>` : ''}
      ${S.me.local && S.me.admin && ['windows', 'macos'].includes(S.me.os) ? `<button class="row has-icon" data-go="#/settings/smb"><span class="ic ic-blue">${I.folder}</span><div class="grow">${HDI18N.h("Windows 檔案分享（445）")}<div class="sub">在檔案總管用 \\\\電腦IP 打開</div></div>${I.chev}</button>` : ''}
      <button class="row has-icon" data-go="#/settings/diag"><span class="ic ic-indigo">${I.code}</span><div class="grow">${HDI18N.h("診斷紀錄")}<div class="sub">${HDI18N.h("程式的錯誤與狀態，查問題用")}</div></div>${I.chev}</button>
      <button class="row has-icon" data-go="#/settings/trash"><span class="ic ic-gray">${I.trash}</span><div class="grow">${HDI18N.h("垃圾桶")}<div class="sub">刪掉的檔案保留 ${A.trash_days ? A.trash_days + ' 天' : '到手動清空'}</div></div>${I.chev}</button>
    </div>

    <div class="section-title">${HDI18N.h("分享資料夾")}</div>
    <div class="group">
      ${A.shares.map((s, i) => `<button class="row has-icon" data-share="${i}"><span class="ic ic-folder">${I.folder}</span><div class="grow"><div class="name">${esc(s.name)}</div><div class="sub" ${s.ok ? '' : 'style="color:var(--red)"'}>${s.ok ? '' : '⚠ 不存在・'}${esc(s.path)}</div></div><span class="value">${s.private?'私人 · '+(s.members?.length||0)+' 位成員':s.guest && A.guest.enabled ? (""+HDI18N.t("訪客可見")+"") : ''}</span>${I.chev}</button>`).join('')}
      <button class="row action" id="addShare">${I.plus.replace('<svg', '<svg width="22" height="22"')} ${HDI18N.h("新增分享資料夾")}</button>
    </div>

    <div class="section-title">${HDI18N.h("帳號")}</div>
    <div class="group">
      ${A.users.map((u, i) => `<button class="row has-icon" data-user="${i}"><span class="ic ${u.role === 'admin' ? 'ic-purple' : u.role === 'editor' ? 'ic-blue' : 'ic-gray'}">${I.user}</span><div class="grow"><div class="name">${esc(u.name)}</div></div><span class="value">${ROLE_NAMES[u.role]}</span>${I.chev}</button>`).join('')}
      <button class="row action" id="addUser">${I.plus.replace('<svg', '<svg width="22" height="22"')} ${HDI18N.h("新增帳號")}</button>
    </div>
    <div class="section-foot">家人朋友用「可編輯」或「唯讀」帳號；這些帳號也能在 Finder / 檔案總管登入。</div>

    ${S.me.signed_in && !S.me.local ? `<div class="section-title">${HDI18N.h("目前帳號")}</div><div class="group"><button class="row danger" id="logout">${HDI18N.h("登出")} ${esc(S.me.name)}</button></div>` : ''}
    <div class="group" style="margin-top:22px"><button class="row has-icon" data-go="#/settings/help"><span class="ic ic-blue">${I.select}</span><div class="grow">${HDI18N.h("使用說明")}</div>${I.chev}</button></div>
    <div class="section-title">${HDI18N.h("更新")}</div>
    <div class="group">
      <div class="row has-icon"><span class="ic ic-blue">${I.download}</span><div class="grow">${HDI18N.h("自動檢查新版本")}<div class="sub" id="updSub">${HDI18N.h("每天到 GitHub 看一次有沒有新版")}</div></div>${sw('sUpd', A.check_updates)}</div>
      <div class="row" style="flex-wrap:wrap;gap:10px"><div class="grow">${HDI18N.h("有新版時")}</div>
        <div class="segmented" id="updMode" style="flex:1 1 280px">${[['notify', (""+HDI18N.t("只通知")+"")], ['click', (""+HDI18N.t("一鍵更新")+"")], ['auto', (""+HDI18N.t("自動更新")+"")]].map(([v, l]) => `<button type="button" data-m="${v}" class="${A.update_mode === v ? 'on' : ''}">${l}</button>`).join('')}</div></div>
      <button class="row action" id="updNow" style="justify-content:center">${HDI18N.h("立即檢查更新")}</button>
    </div>
    <div class="section-foot" id="updNote">${UPD_NOTE[A.update_mode] || ''}</div>

    <div class="section-foot" style="margin-top:28px;text-align:center">${about()}・連接埠 ${A.port}<br><span class="mono" style="font-size:11px">${esc(A.config_path)}</span></div>
  `;

  const set = (body) => api('POST', '/api/admin/settings', body).then((r) => { toast((""+HDI18N.t("已儲存")+"")); return r; }).catch((e) => { fail(e); renderSettings(); });
  $('#sHide').onchange = (e) => set({ hide_system_files: e.target.checked });
  const up = $('#proUp');
  if (up) up.onclick = proSheet;
  const pi = $('#proInfo');
  if (pi) {
    api('GET', '/api/admin/license').then((l) => { const el = $('#proSub'); if (el && l.email) el.textContent = `${l.email}${l.online ? '・Gumroad 授權（連網驗證）' : l.expires ? '・' + new Date(l.expires * 1000).toLocaleDateString(HDI18N.lang) + ' 到期' : '・永久授權'}`; }).catch(() => {});
    pi.onclick = () => actionSheet('HomeDrop Pro', [
      { label: (""+HDI18N.t("更換授權碼")+""), icon: I.lock, run: enterLicense },
      { label: (""+HDI18N.t("移除這台電腦的授權")+""), icon: I.trash, danger: true, run: () => confirmSheet((""+HDI18N.t("移除後 Pro 功能就不能用了（已設定密碼的連結仍然受保護）")+""), (""+HDI18N.t("移除授權")+""), async () => {
        try { await api('POST', '/api/admin/license/remove'); await loadMe(); toast((""+HDI18N.t("已移除")+"")); renderSettings(); } catch (e) { fail(e); }
      }) },
    ]);
  }
  $('#sSleep').onchange = (e) => set({ prevent_sleep: e.target.checked });
  $('#sAwake').onchange = (e) => { set({ always_awake: e.target.checked }); if (e.target.checked) toast(S.me.os === 'macos' ? '已開啟。筆電闔上蓋子仍會睡眠，請接電源並保持打開' : '已開啟。筆電請接上電源'); };
  $('#sUpd').onchange = (e) => set({ check_updates: e.target.checked });
  $('#updMode').querySelectorAll('button').forEach((b) => (b.onclick = async () => {
    await set({ update_mode: b.dataset.m });
    renderSettings();
  }));
  const showUpd = (u) => {
    const sub = $('#updSub');
    if (!sub) return;
    if (u.progress?.phase && u.progress.phase !== 'error') return watchUpdate(u.progress.version);
    if (u.newer && u.one_click) {
      const bad = u.last && !u.last.ok && u.last.version === u.newer ? `<br><span style="color:var(--red)">上次更新沒有成功：${esc(u.last.message)}</span>` : '';
      sub.innerHTML = `<span style="color:var(--blue)">有新版本 v${esc(u.newer)}（目前 v${esc(u.current)}）</span>${bad}`;
      const b = $('#updNow');
      b.textContent = `更新到 v${u.newer}`;
      b.onclick = () => confirmSheet(`更新到 v${u.newer}？HomeDrop 會重新啟動，大約中斷幾秒。設定和授權都會保留。`, (""+HDI18N.t("更新")+""), async () => {
        try { await api('POST', '/api/update/install'); watchUpdate(u.newer); } catch (e) { fail(e); }
      });
    } else if (u.newer) {
      sub.innerHTML = `<span style="color:var(--blue)">有新版本 v${esc(u.newer)}（目前 v${esc(u.current)}）</span>`;
      const b = $('#updNow');
      b.textContent = `下載 v${u.newer}`;
      b.onclick = () => { window.open(u.file || u.url, '_blank', 'noopener'); if (u.file) toast((""+HDI18N.t("開始下載，完成後請換掉舊版")+"")); };
    } else if (u.error && u.checked) sub.textContent = '上次檢查失敗（可能沒有網路）';
    else if (u.checked) sub.textContent = `已是最新版本 v${u.current}・${ago(Math.floor(Date.now() / 1000) - u.checked)}檢查`;
  };
  api('GET', '/api/update').then(showUpd).catch(() => {});
  $('#updNow').onclick = async () => {
    toast((""+HDI18N.t("檢查中…")+""));
    try { const u = await api('GET', '/api/update?check=true'); showUpd(u); toast(u.newer ? `有新版本 v${u.newer}` : u.error ? '檢查失敗，請確認有網路' : (""+HDI18N.t("已是最新版本")+"")); } catch (e) { fail(e); }
  };
  $('#sLocal').onchange = (e) => set({ local_admin: e.target.checked });
  $('#gOn').onchange = async (e) => { await set({ guest_enabled: e.target.checked }); await loadMe(); renderSettings(); };
  $('#gUp').onchange = (e) => set({ guest_upload: e.target.checked });
  view().querySelectorAll('[data-go]').forEach((b) => (b.onclick = () => go(b.dataset.go)));
  $('#sHttps').onchange = async (e) => {
    const on = e.target.checked;
    try {
      toast(on ? '正在開啟安全連線…' : '正在關閉…');
      await api('POST', '/api/admin/https', { enabled: on });
      toast(on ? '已開啟安全連線' : '已關閉安全連線');
    } catch (err) { fail(err); }
    renderSettings();
  };
  const th = $('#trustHere');
  if (th) th.onclick = async () => {
    toast('請在跳出的系統視窗確認');
    try { await api('POST', '/api/admin/https/trust-local'); toast('這台電腦已信任 HomeDrop'); } catch (e) { fail(e); }
  };
  $('#gMax').onclick = () => prompt2((""+HDI18N.t("訪客同時裝置上限")+""), '台數，0 = 不限', String(A.guest_max_devices || 0), async (v) => {
    const n = parseInt(v, 10);
    if (!(n >= 0)) throw new Error((""+HDI18N.t("請輸入數字")+""));
    await api('POST', '/api/admin/settings', { guest_max_devices: n });
    toast((""+HDI18N.t("已儲存")+"")); renderSettings();
  });
  $('#gSpeed').onclick = () => prompt2((""+HDI18N.t("訪客速度上限")+""), 'MB/s，0 = 不限（例：5）', String(A.guest_speed_mbps || 0), async (v) => {
    const n = parseFloat(v);
    if (!(n >= 0)) throw new Error((""+HDI18N.t("請輸入數字")+""));
    await api('POST', '/api/admin/settings', { guest_speed_mbps: n });
    toast((""+HDI18N.t("已儲存")+"")); renderSettings();
  });
  $('#sAuto').onchange = (e) => api('POST', '/api/admin/autostart', { enabled: e.target.checked }).then((r) => toast(r.enabled ? '已開啟開機啟動' : '已關閉開機啟動')).catch((er) => { fail(er); renderSettings(); });
  $('#sName').onclick = () => prompt2((""+HDI18N.t("名稱")+""), '例如：客廳電腦', A.name, async (name) => {
    await api('POST', '/api/admin/settings', { name });
    await loadMe();
    toast('已儲存，重新啟動後 Bonjour 名稱生效');
    renderSettings();
  });
  $('#addShare').onclick = () => shareForm(null, A);
  view().querySelectorAll('[data-share]').forEach((b) => (b.onclick = () => shareForm(A.shares[+b.dataset.share], A)));
  $('#addUser').onclick = () => userForm(null);
  view().querySelectorAll('[data-user]').forEach((b) => (b.onclick = () => userForm(A.users[+b.dataset.user])));
  $('#logout') && ($('#logout').onclick = logout);
}

const about = () => `HomeDrop v${esc(S.me?.version || '')}・開發者 ${esc(S.me?.developer || 'matt')}`;

// ───────── 連線中的裝置 ─────────
let devicesTimer = null;
const prevBytes = new Map();
const ago = (s) => (s < 60 ? (""+HDI18N.t("剛剛")+"") : s < 3600 ? `${Math.floor(s / 60)} 分鐘前` : `${Math.floor(s / 3600)} 小時前`);
const deviceIcon = (label) => (/iPhone|Android/.test(label) ? I.phone : /iPad/.test(label) ? I.phone : /Finder|檔案總管/.test(label) ? I.folder : I.mac);

async function renderDevices(silent) {
  if (!silent) {
    setNav({ title: (""+HDI18N.t("連線中的裝置")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
    view().innerHTML = '<div class="spinner"></div>';
  }
  let d;
  try { d = await api('GET', '/api/admin/devices'); } catch (e) { return silent ? undefined : fail(e); }
  if (!location.hash.startsWith('#/settings/devices')) return;
  clearInterval(devicesTimer);
  devicesTimer = setInterval(() => renderDevices(true), 2000);

  // 用前後兩次的差算即時速度
  const now = Date.now();
  const speed = (key, bytes) => {
    const p = prevBytes.get(key);
    prevBytes.set(key, { b: bytes, t: now });
    return p && now > p.t ? Math.max(0, (bytes - p.b) / ((now - p.t) / 1000)) : 0;
  };
  const online = d.devices.filter((x) => x.online);
  const offline = d.devices.filter((x) => !x.online);
  const row = (x) => {
    const up = speed(x.id + 'u', x.up), down = speed(x.id + 'd', x.down);
    const who = x.local ? (""+HDI18N.t("這台電腦")+"") : x.user ? x.user : (""+HDI18N.t("未登入")+"");
    const rate = up + down > 2048 ? `・⇅ ${fmtSize(up + down)}/s` : '';
    const trans = x.transfers.map((t) => {
      const pct = t.total ? Math.min(100, Math.round((t.done / t.total) * 100)) : null;
      return `<div class="sub" style="color:var(--blue)">${t.dir === 'up' ? '↑ 上傳' : '↓ 下載'} ${esc(t.name)}　${fmtSize(t.done)}${t.total ? ' / ' + fmtSize(t.total) + `（${pct}%）` : ''}</div>`;
    }).join('');
    return `<button class="row has-icon" data-dev="${esc(x.id)}"><span class="ic ${x.online ? (x.guest ? 'ic-orange' : 'ic-green') : 'ic-gray'}">${deviceIcon(x.label)}</span><div class="grow"><div class="name">${esc(x.label)}　<span style="color:var(--text2);font-weight:400">${x.guest ? (""+HDI18N.t("訪客")+"") : esc(who)}</span></div><div class="sub">${esc(x.ip)}・${x.online ? (x.idle_secs < 5 ? (""+HDI18N.t("使用中")+"") : (""+HDI18N.t("在線")+"")) : ago(x.idle_secs)}${rate}${x.limited ? '・已限速' : ''}</div>${trans}</div>${x.local ? '' : I.chev}</button>`;
  };
  const scroll = scrollY;
  view().innerHTML = `
    <div class="section-title">在線（${online.length}）</div>
    <div class="group">${online.map(row).join('') || '<div class="row"><div class="grow sub">目前沒有裝置</div></div>'}</div>
    <div class="section-foot">每 2 秒自動更新。點一台裝置可以封鎖它，或讓那個帳號在所有裝置登出。</div>
    ${offline.length ? `<div class="section-title">最近 1 小時連過</div><div class="group">${offline.map(row).join('')}</div>` : ''}
    ${d.blocked.length ? `<div class="section-title">已封鎖（${d.blocked.length}）</div><div class="group">${d.blocked.map((b) => `<button class="row has-icon" data-unblock="${esc(b.ip)}"><span class="ic ic-red">${I.lock}</span><div class="grow"><div class="name">${esc(b.ip)}</div><div class="sub">${esc(b.label || '')}</div></div><span class="value" style="color:var(--blue)">${HDI18N.h("解除")}</span></button>`).join('')}</div>` : ''}
  `;
  if (silent) scrollTo(0, scroll);
  view().querySelectorAll('[data-dev]').forEach((b) => (b.onclick = () => {
    const x = d.devices.find((v) => v.id === b.dataset.dev);
    if (!x || x.local) return;
    const acts = [];
    if (x.ip !== d.me) acts.push({ label: `${HDI18N.t("封鎖")} ${x.ip}`, icon: I.lock, danger: true, run: () => confirmSheet(`封鎖後這台裝置（${x.label}・${x.ip}）會立刻斷線，之後無法再連進來，直到你解除。`, (""+HDI18N.t("封鎖")+""), async () => {
      try { await api('POST', '/api/admin/block', { ip: x.ip, block: true, label: `${x.label} ${x.user || ''}`.trim() }); toast('已封鎖'); renderDevices(true); } catch (e) { fail(e); }
    }) });
    if (x.user && !x.guest) acts.push({ label: `讓「${x.user}」在所有裝置登出`, icon: I.logout, run: async () => {
      try { await api('POST', '/api/admin/logout-user', { name: x.user }); toast('已登出，需要重新輸入密碼'); } catch (e) { fail(e); }
    } });
    actionSheet(`${x.label}・${x.ip}・${x.user || (""+HDI18N.t("未登入")+"")}・已傳輸 ↑${fmtSize(x.up)} ↓${fmtSize(x.down)}`, acts);
  }));
  view().querySelectorAll('[data-unblock]').forEach((b) => (b.onclick = async () => {
    try { await api('POST', '/api/admin/block', { ip: b.dataset.unblock, block: false }); toast('已解除封鎖'); renderDevices(true); } catch (e) { fail(e); }
  }));
}

// ───────── 活動紀錄 ─────────
const ACTION_ICON = {
  硬碟備份: ['ic-indigo', 'drive'], 同步: ['ic-indigo', 'sync'], 上傳: ['ic-blue', 'upload'], 收件: ['ic-indigo', 'inbox'], 備份照片: ['ic-green', 'image'], 自動備份: ['ic-green', 'image'], 建立收件連結: ['ic-indigo', 'inbox'], 下載: ['ic-teal', 'download'], 打包下載: ['ic-teal', 'zip'], 刪除: ['ic-red', 'trash'], 永久刪除: ['ic-red', 'trash'], 還原: ['ic-green', 'upload'], 重新命名: ['ic-orange', 'pencil'], '搬移 / 改名': ['ic-orange', 'pencil'], 新增資料夾: ['ic-blue', 'newFolder'], 登入: ['ic-green', 'user'], 登入失敗: ['ic-red', 'lock'], 封鎖裝置: ['ic-red', 'lock'], 解除封鎖: ['ic-green', 'lock'], 強制登出: ['ic-orange', 'logout'] };

async function renderActivity() {
  setNav({ title: (""+HDI18N.t("活動紀錄")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') }, search: true });
  $('#search').value = '';
  const draw = async () => {
    let d;
    try { d = await api('GET', '/api/admin/activity?limit=500&q=' + encodeURIComponent($('#search').value.trim())); } catch (e) { return fail(e); }
    // 依日期分組；每筆只留一行，點了才看是誰、哪台裝置
    const days = [];
    for (const a of d.items) {
      const x = new Date(a.t * 1000), k = x.toDateString();
      if (days.at(-1)?.k !== k) days.push({ k, x, items: [] });
      days.at(-1).items.push(a);
    }
    const today = new Date(), yest = new Date(); yest.setDate(today.getDate() - 1);
    const dayName = (g) => g.k === today.toDateString() ? (""+HDI18N.t("今天")+"") : g.k === yest.toDateString() ? (""+HDI18N.t("昨天")+"")
      : g.x.toLocaleDateString(HDI18N.lang, { year: g.x.getFullYear() === today.getFullYear() ? undefined : 'numeric', month: 'long', day: 'numeric', weekday: 'short' });
    const time = (t) => new Date(t * 1000).toLocaleTimeString(HDI18N.lang, { hour: '2-digit', minute: '2-digit', hour12: false });
    // 收合時只留檔名；「舊 → 新」之類的說明不動
    const brief = (p) => /^\/[^→]*$/.test(p) ? p.split('/').filter(Boolean).pop() || p : p;
    const searching = !!$('#search').value.trim();
    view().innerHTML = d.items.length ? days.map((g, i) => `<details class="group act-day" ${searching || i === 0 ? 'open' : ''}>
      <summary class="row"><div class="grow"><b>${dayName(g)}</b></div><span class="value">${g.items.length} 筆</span>${I.chev}</summary>
      ${g.items.map((a) => {
        const [c, ic] = ACTION_ICON[a.action] || ['ic-gray', 'file'];
        return `<details class="act"><summary class="row has-icon"><span class="ic ${c}">${I[ic] || I.file}</span><div class="grow"><div class="name"><b>${esc(a.action)}</b>　${esc(brief(a.detail))}</div></div><span class="value">${time(a.t)}</span></summary>
          <div class="act-more"><div class="act-path">${esc(a.detail)}</div><div>${[a.user, a.device, a.ip].filter(Boolean).map(esc).join('・')}</div></div></details>`;
      }).join('')}</details>`).join('') + `<div class="section-foot" style="text-align:center">顯示最近 ${d.items.length} 筆，點一下看詳細。完整紀錄存在設定資料夾的 activity.log。</div>`
      : `<div class="empty">${I.emptyBox}<b>沒有紀錄</b>${$('#search').value ? '換個關鍵字試試' : '有人上傳、刪除或登入時會記在這裡'}</div>`;
  };
  view().innerHTML = '<div class="spinner"></div>';
  let t;
  $('#search').oninput = () => { clearTimeout(t); t = setTimeout(draw, 250); };
  draw();
}

// ───────── 垃圾桶 ─────────
async function renderTrash() {
  setNav({ title: (""+HDI18N.t("垃圾桶")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/admin/trash'); } catch (e) { return fail(e); }
  const total = d.items.reduce((n, x) => n + x.size, 0);
  const left = (x) => (d.days ? Math.max(0, d.days - Math.floor((Date.now() / 1000 - x.deleted_at) / 86400)) : null);
  view().innerHTML = `
    ${d.items.length ? `<div class="group">${d.items.map((x, i) => {
      const k = kindOf({ name: x.name, dir: x.dir });
      const l = left(x);
      return `<button class="row file tap" data-i="${i}"><span class="ic ic-${k}">${I[k]}</span><div class="grow"><div class="name">${esc(x.name)}</div><div class="sub">/${esc(x.share)}/${esc(x.rel)}</div><div class="sub">${fmtSize(x.size)}・${esc(x.deleted_by)} 刪除於 ${fmtDate(x.deleted_at)}${l !== null ? `・${l} 天後永久刪除` : ''}</div></div>${I.chev}</button>`;
    }).join('')}</div>` : `<div class="empty">${I.trash.replace('<svg', '<svg width="64" height="64" style="stroke-width:1.5"')}<b>垃圾桶是空的</b>刪掉的檔案會先放在這裡</div>`}
    <div class="group" style="margin-top:22px">
      <button class="row has-icon" id="tDays"><span class="ic ic-gray">${I.power}</span><div class="grow">自動永久刪除</div><span class="value">${d.days ? d.days + ' 天後' : '不自動刪除'}</span>${I.chev}</button>
      ${d.items.length ? `<button class="row danger" id="tEmpty">清空垃圾桶（${d.items.length} 項・${fmtSize(total)}）</button>` : ''}
    </div>
    <div class="section-foot">垃圾桶放在每個分享資料夾裡的隱藏資料夾 .homedrop-trash，還原時會回到原本的位置。</div>`;
  view().querySelectorAll('[data-i]').forEach((b) => (b.onclick = () => {
    const x = d.items[+b.dataset.i];
    actionSheet(`${x.name}（${fmtSize(x.size)}）`, [
      { label: (""+HDI18N.t("還原")+""), icon: I.upload, run: async () => {
        try { const r = await api('POST', '/api/admin/trash/restore', { share: x.share, id: x.id }); toast('已還原到 ' + r.path); renderTrash(); } catch (e) { fail(e); }
      } },
      { label: (""+HDI18N.t("永久刪除")+""), icon: I.trash, danger: true, run: () => confirmSheet('永久刪除後無法復原', (""+HDI18N.t("永久刪除")+""), async () => {
        try { await api('POST', '/api/admin/trash/purge', { share: x.share, id: x.id }); toast('已永久刪除'); renderTrash(); } catch (e) { fail(e); }
      }) },
    ]);
  }));
  $('#tDays').onclick = () => prompt2('自動永久刪除', '天數，0 = 不自動刪除', String(d.days || 0), async (v) => {
    const n = parseInt(v, 10);
    if (!(n >= 0)) throw new Error((""+HDI18N.t("請輸入數字")+""));
    await api('POST', '/api/admin/settings', { trash_days: n });
    toast((""+HDI18N.t("已儲存")+"")); renderTrash();
  });
  const e = $('#tEmpty');
  if (e) e.onclick = () => confirmSheet(`清空後 ${d.items.length} 個項目都無法復原`, '清空垃圾桶', async () => {
    try {
      for (const sh of [...new Set(d.items.map((x) => x.share))]) await api('POST', '/api/admin/trash/purge', { share: sh });
      toast('已清空'); renderTrash();
    } catch (err) { fail(err); }
  });
}

// ───────── 備份照片（網頁版）─────────
// 在手機網頁選照片 → 依拍攝日期存到「備份資料夾 / 帳號 / 年 / 月」；備份過的自動跳過；斷線、切出去回來都能接著傳。
const WB = { running: false, items: [], done: 0, skipped: 0, failed: 0, bytes: 0, total: 0, cancelled: false, lock: null };
const WB_PARALLEL = 2;
const canWebBackup = () => S.me?.signed_in && S.me?.can_upload;

function wbCard() {
  if (!canWebBackup()) return '';
  const busy = WB.running ? `<div class="sub">${HDI18N.h("備份中")} ${WB.done + WB.skipped}/${WB.items.length}</div>` : '<div class="sub">把這支手機的照片、影片存到這台電腦</div>';
  return `<div class="group" style="margin-bottom:14px"><button class="row has-icon" id="wbGo"><span class="ic ic-green">${I.upload}</span><div class="grow">${HDI18N.h("備份照片")}${busy}</div>${I.chev}</button></div>`;
}
function wbBind() { const b = $('#wbGo'); if (b) b.onclick = () => go('#/backup'); }

// 已備份過的檔案（記在這個瀏覽器裡，再選到就不用重傳）
let wbSeen = null, wbSaveTimer = 0;
const wbKey = () => 'hd_wb_' + (S.me?.name || '');
function wbSeenSet() {
  if (!wbSeen) { try { wbSeen = new Set(JSON.parse(localStorage.getItem(wbKey()) || '[]')); } catch { wbSeen = new Set(); } }
  return wbSeen;
}
function wbRemember(id) {
  wbSeenSet().add(id);
  clearTimeout(wbSaveTimer);
  wbSaveTimer = setTimeout(() => { try { localStorage.setItem(wbKey(), JSON.stringify([...wbSeen].slice(-30000))); } catch { /* 空間不足就算了：伺服器也會擋重複 */ } }, 800);
}

async function renderWebBackup() {
  const back = { label: (""+HDI18N.t("相簿")+""), run: () => go('#/photos/' + (S.photoPath || []).map(encodeURIComponent).join('/')) };
  setNav({ title: (""+HDI18N.t("備份照片")+""), back });
  if (!S.me.signed_in) {
    view().innerHTML = `<div class="empty">${I.lock}<b>請先登入</b>登入後才能把照片備份到自己的資料夾</div><div class="group"><button class="row action" id="wbLogin" style="justify-content:center">${HDI18N.h("登入")}</button></div>`;
    $('#wbLogin').onclick = showLogin;
    return;
  }
  if (!S.me.can_upload) {
    view().innerHTML = `<div class="empty">${I.lock}<b>這個帳號不能上傳</b>請管理員把你的帳號改成「可編輯」</div>`;
    return;
  }
  view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/webbackup/info'); } catch (e) { return fail(e); }
  if (S.tab !== 'photos' || !location.hash.startsWith('#/backup')) return;
  if (!d.ready) {
    view().innerHTML = `<div class="empty">${I.upload.replace('<svg', '<svg width="56" height="56" style="color:#c4c4c7"')}<b>還不能備份</b>${esc(d.error || '')}</div>${S.me.role === 'admin' ? `<div class="group"><button class="row action" id="wbSet" style="justify-content:center">設定備份位置</button></div>` : ''}`;
    if ($('#wbSet')) $('#wbSet').onclick = () => go('#/settings/backup');
    return;
  }
  const last = d.last ? new Date(d.last * 1000) : null;
  const lastText = last ? `${last.getFullYear()} 年 ${last.getMonth() + 1} 月 ${last.getDate()} 日 ${String(last.getHours()).padStart(2, '0')}:${String(last.getMinutes()).padStart(2, '0')}` : '還沒備份過';
  view().innerHTML = `
    <div class="group">
      <div class="row has-icon"><span class="ic ic-blue">${I.folder}</span><div class="grow">存到<div class="sub">${esc(d.dir)} / 年 / 月</div></div></div>
      <div class="row has-icon"><span class="ic ic-green">${I.image}</span><div class="grow">上次備份到<div class="sub" id="wbLast">${esc(lastText)}</div></div></div>
    </div>
    <div class="section-foot">${last ? `這次請選 <b>${last.getMonth() + 1}/${last.getDate()}</b> 之後拍的照片。多選一些也沒關係，備份過的會自動跳過。` : '第一次備份：可以一次選很多張，傳不完下次再選，備份過的會自動跳過。'}</div>
    <div class="group"><button class="row action" id="wbPick" style="justify-content:center;font-weight:600">${I.upload.replace('<svg', '<svg width="20" height="20"')} 選擇要備份的照片和影片</button></div>
    <div id="wbProg"></div>
    <div class="section-foot">
      ・照片會依<b>拍攝日期</b>整理到「年 / 月」資料夾。<br>
      ・上傳時請讓這個畫面開著；切到別的 App 或鎖螢幕會暫停，回來會從中斷的地方接著傳。<br>
      ・可以把這個網頁「加入主畫面」，下次點一下就能備份。
    </div>
    <input type="file" id="wbFiles" accept="image/*,video/*" multiple hidden>`;
  $('#wbPick').onclick = () => { if (WB.running) return toast('正在備份，請等這批傳完'); $('#wbFiles').click(); };
  $('#wbFiles').onchange = (e) => { const f = [...e.target.files]; e.target.value = ''; if (f.length) wbStart(f); };
  wbDraw();
}

function wbStart(files) {
  const seen = wbSeenSet();
  Object.assign(WB, { running: true, items: [], done: 0, skipped: 0, failed: 0, bytes: 0, total: 0, cancelled: false, started: Date.now() });
  for (const file of files) {
    const it = { file, rel: file.name, dest: '/~webbackup/' + S.me.name, loaded: 0, state: 'wait' };
    it.id = uploadId(it);
    if (seen.has(it.id)) { it.state = 'skip'; WB.skipped++; }
    else WB.total += file.size;
    WB.items.push(it);
  }
  wbWake(true);
  wbDraw();
  const queue = WB.items.filter((x) => x.state === 'wait');
  const worker = async () => { for (let it; (it = queue.shift()); ) { if (WB.cancelled) { it.state = 'err'; it.err = (""+HDI18N.t("已取消")+""); WB.failed++; continue; } await wbOne(it); wbDraw(); } };
  Promise.all(Array.from({ length: WB_PARALLEL }, worker)).then(wbFinished);
}

function wbFinished() {
  WB.running = false;
  wbWake(false);
  wbDraw();
  const added = WB.done, skip = WB.skipped, bad = WB.failed;
  toast(bad ? `完成：新增 ${added}、略過 ${skip}、${bad} 個失敗` : added ? `備份完成：新增 ${added} 個${skip ? `，略過 ${skip} 個已備份的` : ''}` : `這些都備份過了（${skip} 個），不用再傳`, bad > 0);
  // 更新「上次備份到」
  api('GET', '/api/webbackup/info').then((d) => {
    const el = $('#wbLast');
    if (el && d.last) { const x = new Date(d.last * 1000); el.textContent = `${x.getFullYear()} 年 ${x.getMonth() + 1} 月 ${x.getDate()} 日 ${String(x.getHours()).padStart(2, '0')}:${String(x.getMinutes()).padStart(2, '0')}`; }
  }).catch(() => {});
}

// 傳的時候不讓螢幕自動關掉（支援的瀏覽器才有）
async function wbWake(on) {
  try {
    if (on && 'wakeLock' in navigator && !WB.lock) { WB.lock = await navigator.wakeLock.request('screen'); WB.lock.addEventListener?.('release', () => (WB.lock = null)); }
    if (!on && WB.lock) { await WB.lock.release(); WB.lock = null; }
  } catch { WB.lock = null; }
}
document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible' && WB.running) wbWake(true); });

function wbPut(it, q, blob) {
  return new Promise((resolve) => {
    const x = new XMLHttpRequest();
    x.open('PUT', '/api/webbackup?' + q);
    x.setRequestHeader('x-hd', '1');
    x.setRequestHeader('content-type', 'application/octet-stream');
    const base = it.offset;
    x.upload.onprogress = (e) => { WB.bytes += base + e.loaded - it.loaded; it.loaded = base + e.loaded; wbThrottle(); };
    x.onload = () => { let data = null; try { data = JSON.parse(x.responseText); } catch { /* 非 JSON */ } resolve({ status: x.status, data }); };
    x.onerror = x.ontimeout = () => resolve({ status: 0 });
    x.onabort = () => resolve({ status: x.stalled ? 0 : -1 });
    watchStall(x, it.file.size);
    it.xhr = x;
    x.send(blob);
  });
}

async function wbOne(it) {
  it.state = 'up';
  const size = it.file.size;
  const base = { name: it.file.name, id: it.id };
  const ask = async () => { try { const r = await fetchT('/api/webbackup?' + new URLSearchParams(base)); if (r.ok) return Math.min((await r.json()).offset || 0, size); } catch { /* 下一輪再問 */ } return null; };
  it.offset = (await ask()) || 0;
  WB.bytes += it.offset - it.loaded; it.loaded = it.offset;
  let tries = 0;
  for (;;) {
    if (WB.cancelled) { it.state = 'err'; it.err = (""+HDI18N.t("已取消")+""); WB.failed++; return; }
    const end = Math.min(it.offset + CHUNK, size);
    const q = new URLSearchParams({ ...base, offset: it.offset, total: size, mtime: String(it.file.lastModified || '') });
    const { status, data } = await wbPut(it, q, it.file.slice(it.offset, end));
    if (status === -1) { it.state = 'err'; it.err = (""+HDI18N.t("已取消")+""); WB.failed++; return; }
    if (status >= 200 && status < 300) {
      tries = 0;
      if (data?.done) {
        WB.bytes += size - it.loaded; it.loaded = size;
        if (data.duplicate) { it.state = 'skip'; WB.skipped++; } else { it.state = 'done'; WB.done++; }
        wbRemember(it.id);
        return;
      }
      it.offset = data.offset;
      continue;
    }
    if (status === 409 && data?.error === 'offset') { it.offset = data.offset; continue; }
    if (status >= 400 && status < 500 && ![408, 409, 429].includes(status)) { it.state = 'err'; it.err = data?.error || (""+HDI18N.t("錯誤")+" ") + status; WB.failed++; return; }
    if (status === 0 && await unreadable(it.file)) { it.state = 'err'; it.err = (""+HDI18N.t("手機讀不到這個檔案，請重新選一次")+""); WB.failed++; return; }
    tries++;
    if (tries > 40) { it.state = 'err'; it.err = '連線一直中斷，請稍後再選一次（會接著傳）'; WB.failed++; return; }
    it.state = 'retry';
    wbDraw();
    await waitRetry(Math.min(30000, 1000 * 2 ** Math.min(tries - 1, 5)));
    it.state = 'up';
    const cur = await ask();
    if (cur !== null) it.offset = cur;
  }
}

let wbDrawPending = false;
function wbThrottle() { if (wbDrawPending) return; wbDrawPending = true; setTimeout(() => { wbDrawPending = false; wbDraw(); }, 300); }

function wbDraw() {
  const el = $('#wbProg');
  if (!el || !WB.items.length) { if (el) el.innerHTML = ''; return; }
  const n = WB.items.length, fin = WB.done + WB.skipped + WB.failed;
  const pct = WB.total ? Math.min(100, (WB.bytes / WB.total) * 100) : (fin / n) * 100;
  const retry = WB.items.some((i) => i.state === 'retry');
  const cur = WB.items.filter((i) => i.state === 'up' || i.state === 'retry').map((i) => i.file.name).slice(0, 2).join('、');
  const title = WB.running ? (retry ? (""+HDI18N.t("連線中斷，自動重試中…")+"") : `${HDI18N.t("備份中")} ${fin}/${n}`) : (WB.failed ? `完成，${WB.failed} 個失敗` : '備份完成');
  const errs = WB.items.filter((i) => i.state === 'err').slice(0, 5).map((i) => `<div class="sub" style="color:var(--red)">${esc(i.file.name)}：${esc(i.err || '')}</div>`).join('');
  el.innerHTML = `
    <div class="section-title">${esc(title)}</div>
    <div class="group" style="padding:14px 16px">
      <div style="height:6px;border-radius:3px;background:var(--fill);overflow:hidden"><div style="height:100%;width:${pct.toFixed(1)}%;background:var(--green);transition:width .3s"></div></div>
      <div style="display:flex;justify-content:space-between;margin-top:10px;font-size:14px">
        <span>${HDI18N.h("新增")} <b>${WB.done}</b></span><span>略過 <b>${WB.skipped}</b></span><span>失敗 <b style="${WB.failed ? 'color:var(--red)' : ''}">${WB.failed}</b></span><span>共 ${n}</span>
      </div>
      ${WB.running && cur ? `<div class="sub" style="margin-top:8px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">正在傳：${esc(cur)}</div>` : ''}
      ${WB.total ? `<div class="sub" style="margin-top:4px">${fmtSize(Math.min(WB.bytes, WB.total))} / ${fmtSize(WB.total)}</div>` : ''}
      ${errs}
    </div>
    ${WB.running ? '<div class="group"><button class="row action" id="wbStop" style="justify-content:center;color:var(--red)">停止備份</button></div>' : ''}`;
  if ($('#wbStop')) $('#wbStop').onclick = () => { WB.cancelled = true; WB.items.forEach((i) => i.xhr?.abort()); };
}

// ───────── 硬碟空間 ─────────
async function renderStorage(refresh) {
  setNav({ title: (""+HDI18N.t("硬碟空間")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') }, actions: [{ icon: I.sync, label: '重新計算', run: () => renderStorage(true) }] });
  view().innerHTML = '<div class="spinner"></div><div class="section-foot" style="text-align:center">計算資料夾大小中，檔案很多時要等一下…</div>';
  let d;
  try { d = await api('GET', '/api/admin/storage' + (refresh ? '?refresh=true' : '')); } catch (e) { return fail(e); }
  if (!location.hash.startsWith('#/settings/storage')) return;
  const bar = (used, total, low) => `<div style="height:8px;border-radius:4px;background:var(--fill);overflow:hidden;margin-top:6px"><div style="height:100%;width:${total ? Math.min(100, (used / total) * 100).toFixed(1) : 0}%;background:var(--${low ? 'red' : 'blue'})"></div></div>`;
  const vols = d.volumes.map((v) => `<div class="row"><div class="grow"><div class="name">${v.low ? '⚠ ' : ''}「${esc(v.share)}」所在的硬碟</div><div class="sub" style="${v.low ? 'color:var(--red)' : ''}">剩 ${fmtSize(v.free)} / 共 ${fmtSize(v.total)}${v.low ? '・快滿了' : ''}</div>${bar(v.total - v.free, v.total, v.low)}</div></div>`).join('');
  const shares = d.shares.map((s) => {
    if (s.missing) return `<div class="section-title">${esc(s.name)}</div><div class="group"><div class="row"><div class="grow sub" style="color:var(--red)">資料夾不存在（外接硬碟沒接上？）</div></div></div>`;
    const max = s.children[0]?.size || 1;
    return `<div class="section-title">${esc(s.name)}・${fmtSize(s.size)}・${s.files.toLocaleString()} 個檔案</div>
      <div class="group">
        ${s.children.map((c) => `<button class="row has-icon" data-open="${esc(s.name)}" data-sub="${esc(c.name)}" data-dir="${c.dir ? 1 : ''}"><span class="ic ic-${c.dir ? 'folder' : kindOf(c)}">${I[c.dir ? 'folder' : kindOf(c)]}</span><div class="grow"><div class="name">${esc(c.name)}</div><div class="sub">${fmtSize(c.size)}</div>${bar(c.size, max, false)}</div>${I.chev}</button>`).join('') || '<div class="row"><div class="grow sub">空的</div></div>'}
        ${s.trash ? `<button class="row has-icon" data-go="#/settings/trash"><span class="ic ic-gray">${I.trash}</span><div class="grow"><div class="name">${HDI18N.h("垃圾桶")}</div><div class="sub">${fmtSize(s.trash)}・清空可以空出這些空間</div></div>${I.chev}</button>` : ''}
      </div>`;
  }).join('');
  view().innerHTML = `<div class="section-title">硬碟</div><div class="group">${vols || '<div class="row"><div class="grow sub">沒有分享資料夾</div></div>'}</div>
    <div class="section-foot">剩不到 5%（或少於 2 GB）時，這台電腦會跳通知提醒，一天最多一次。</div>${shares}
    <div class="section-foot">只列出每個分享裡最大的 8 個項目。結果會記住 10 分鐘，要最新的請按右上角重新計算。</div>`;
  view().querySelectorAll('[data-open]').forEach((b) => (b.onclick = () => {
    const parts = [b.dataset.open];
    if (b.dataset.dir) parts.push(b.dataset.sub);
    else S.openAfter = b.dataset.sub;
    S.tab = 'files';
    goPath(parts);
  }));
  view().querySelectorAll('[data-go]').forEach((b) => (b.onclick = () => go(b.dataset.go)));
}

// ───────── 外接硬碟自動備份（Pro）─────────
async function renderDrives(quiet) {
  setNav({ title: '外接硬碟備份', back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  if (!quiet) view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/admin/drives'); } catch (e) { return quiet ? undefined : fail(e); }
  if (!location.hash.startsWith('#/settings/drives')) return;
  const sig = JSON.stringify(d) + Math.floor(Date.now() / 60000);
  if (quiet && sig === renderDrives.sig) return;
  renderDrives.sig = sig;
  const now = () => Math.floor(Date.now() / 1000);
  const st = (j) => {
    const s = j.status;
    if (s.state === 'running') return ['ic-blue', `備份中… ${s.total ? `${s.done} / ${s.total}` : ''}`];
    if (s.state === 'error') return ['ic-red', s.message];
    if (!j.enabled) return ['ic-gray', '已暫停（插上硬碟也不會自動備份）'];
    if (!s.connected) return ['ic-gray', `等待插入「${j.drive}」${s.last_ok ? `・上次備份 ${ago(now() - s.last_ok)}` : ''}`];
    if (s.state === 'ok') return ['ic-green', `已備份・${s.files} 個檔案・${ago(now() - s.last_ok)}・硬碟剩 ${fmtSize(s.free)}`];
    return ['ic-gray', (""+HDI18N.t("準備中…")+"")];
  };
  const jobs = d.jobs.map((j, i) => {
    const [c, t] = st(j);
    return `<button class="row has-icon" data-j="${i}"><span class="ic ${c}">${I.drive}</span><div class="grow"><div class="name">${esc(j.share)} → ${esc(j.status.drive || j.drive)}</div><div class="sub" style="${c === 'ic-red' ? 'color:var(--red)' : ''}">${esc(t)}</div></div>${I.chev}</button>`;
  }).join('');
  const y = scrollY;
  view().innerHTML = `
    <div class="section-title">備份 ${PRO}</div>
    <div class="group">
      ${jobs}
      <button class="row action" id="dvAdd" style="justify-content:center">${I.plus.replace('<svg', '<svg width="20" height="20"')} 新增備份</button>
    </div>
    <div class="section-foot">
      插上硬碟就自動開始，只複製新增和改過的檔案；硬碟一直插著時，每小時再備份一次。<br>
      硬碟上會有「HomeDrop 備份 / 分享名稱 / 最新」，跟電腦上一模一樣；被改掉、刪掉的檔案移到「舊版本」，依時間分資料夾。沒有 HomeDrop 也能直接打開。<br>
      備份完會跳通知，看到「可以安全退出硬碟」再拔。
    </div>
    <div class="section-title">目前接著的硬碟</div>
    <div class="group">
      ${d.volumes.length ? d.volumes.map((v) => `<div class="row has-icon"><span class="ic ic-teal">${I.drive}</span><div class="grow"><div class="name">${esc(v.name)}</div><div class="sub">剩 ${fmtSize(v.free)} / 共 ${fmtSize(v.total)}</div></div></div>`).join('') : '<div class="row"><div class="grow sub">沒有偵測到外接硬碟或隨身碟</div></div>'}
    </div>`;
  if (quiet) scrollTo(0, y);
  $('#dvAdd').onclick = () => (!d.pro ? proSheet() : d.volumes.length ? driveAddSheet(d) : toast('請先插上外接硬碟'));
  view().querySelectorAll('[data-j]').forEach((b) => (b.onclick = () => {
    const j = d.jobs[+b.dataset.j];
    const act = (a, extra = {}) => async () => {
      try { await api('POST', '/api/admin/drives/act', { id: j.id, act: a, ...extra }); if (a !== 'reveal') toast({ run: (""+HDI18N.t("開始備份")+""), pause: (""+HDI18N.t("已暫停")+""), resume: '已繼續', delete: '已移除（硬碟上的檔案保留）', keep: (""+HDI18N.t("已更新")+"") }[a]); renderDrives(true); } catch (e) { fail(e); }
    };
    const acts = [];
    if (j.status.connected) acts.push({ label: '立即備份', run: act('run') });
    if (j.status.connected && S.me.local) acts.push({ label: '在 Finder／檔案總管中打開備份', run: act('reveal') });
    acts.push({ label: `舊版本保留：${j.keep_days ? j.keep_days + ' 天' : (""+HDI18N.t("永久")+"")}（點此更改）`, run: () => actionSheet('舊版本要保留多久？', [7, 30, 90, 365, 0].map((n) => ({ label: n ? `${n} 天` : '永久保留', run: act('keep', { keep_days: n }) }))) });
    acts.push(j.enabled ? { label: '暫停自動備份', run: act('pause') } : { label: '繼續自動備份', run: act('resume') });
    acts.push({ label: '移除這個備份', danger: true, run: () => confirmSheet('不再自動備份。硬碟上已經備份的檔案會保留。', (""+HDI18N.t("移除")+""), act('delete')) });
    actionSheet(`${j.share} → ${j.drive}`, acts);
  }));
  clearInterval(devicesTimer);
  devicesTimer = setInterval(() => (location.hash.startsWith('#/settings/drives') && !$('#sheet').classList.contains('on') ? renderDrives(true) : null), 3000);
}

function driveAddSheet(d) {
  formSheet('新增外接硬碟備份', `
    <div class="group" style="margin-top:8px">
      <div class="row"><div style="width:120px">要備份的資料夾</div>${shareSelect('dvShare', d.shares)}</div>
      <div class="row"><div style="width:120px">備份到</div><select id="dvVol" style="flex:1;border:0;background:none;color:var(--text2);font-size:17px;text-align:right">${d.volumes.map((v) => `<option value="${esc(v.path)}">${esc(v.name)}（剩 ${fmtSize(v.free)}）</option>`).join('')}</select></div>
      <div class="row"><div style="width:120px">舊版本保留</div><select id="dvKeep" style="flex:1;border:0;background:none;color:var(--text2);font-size:17px;text-align:right"><option value="7">7 天</option><option value="30" selected>30 天</option><option value="90">90 天</option><option value="365">1 年</option><option value="0">${HDI18N.h("永久")}</option></select></div>
    </div>
    <div class="section-foot">之後只要插上這顆硬碟就會自動備份。第一次會複製全部檔案，可能要一段時間。</div>`, async (sh) => {
    await api('POST', '/api/admin/drives/job', { share: $('#dvShare', sh).value, volume: $('#dvVol', sh).value, keep_days: +$('#dvKeep', sh).value });
    toast('已建立，開始備份');
    setTimeout(() => renderDrives(true), 400);
  }, (""+HDI18N.t("開始備份")+""));
}

// ───────── 多台電腦同步（Pro）─────────
async function renderSync(quiet) {
  setNav({ title: (""+HDI18N.t("多台電腦同步")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  if (!quiet) view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/admin/sync'); } catch (e) { return quiet ? undefined : fail(e); }
  if (!location.hash.startsWith('#/settings/sync')) return;
  // 背景更新：內容沒變就不重畫（避免點到一半畫面跳動）
  const sig = JSON.stringify(d) + Math.floor(Date.now() / 60000);
  if (quiet && sig === renderSync.sig) return;
  renderSync.sig = sig;
  const stateText = (s, j) => {
    if (!j.enabled) return ['ic-gray', (""+HDI18N.t("已暫停")+"")];
    if (s.state === 'running') return ['ic-blue', '同步中…'];
    if (s.state === 'confirm') return ['ic-orange', s.message];
    if (s.state === 'error') return ['ic-red', s.message || '同步失敗'];
    if (s.state === 'ok') return ['ic-green', `已同步・${s.files} 個檔案・${ago(Math.floor(Date.now() / 1000) - s.last_ok)}`];
    return ['ic-gray', '等待第一次同步'];
  };
  const jobs = d.jobs.map((j, i) => {
    const [c, t] = stateText(j.status, j);
    const last = j.status.state === 'ok' && (j.status.pushed + j.status.pulled + j.status.deleted) ? `<div class="sub">上次：傳過去 ${j.status.pushed}、拿回來 ${j.status.pulled}、刪除 ${j.status.deleted}${j.status.conflicts ? `、衝突 ${j.status.conflicts}` : ''}</div>` : '';
    return `<button class="row has-icon" data-j="${i}"><span class="ic ${c}">${I.sync}</span><div class="grow"><div class="name">${esc(j.share)} ⇄ ${esc(j.remote_name)}・${esc(j.remote_share)}</div><div class="sub" style="${c === 'ic-red' || c === 'ic-orange' ? 'color:var(--' + (c === 'ic-red' ? 'red' : 'orange') + ')' : ''}">${esc(t)}</div>${last}</div>${I.chev}</button>`;
  }).join('');
  const keys = d.keys.map((k, i) => `<button class="row has-icon" data-k="${i}"><span class="ic ic-teal">${I.laptop}</span><div class="grow"><div class="name">${esc(k.label)}</div><div class="sub">可同步「${esc(k.share)}」・${k.last_seen ? '最後連線 ' + ago(Math.floor(Date.now() / 1000) - k.last_seen) : '還沒連線過'}</div></div>${I.chev}</button>`).join('');
  const y = scrollY;
  view().innerHTML = `
    <div class="section-title">這台電腦的同步 ${PRO}</div>
    <div class="group">
      ${jobs}
      <button class="row action" id="syAdd" style="justify-content:center">${I.plus ? I.plus.replace('<svg', '<svg width="20" height="20"') : ''} 新增同步（貼上配對碼）</button>
    </div>
    <div class="section-foot">每分鐘自動比對一次，兩邊新增、修改、刪除都會同步。刪除的檔案會先進垃圾桶；兩邊同時改了同一個檔案，會保留兩份（較舊的改名成「衝突副本」）。兩台電腦要開著、在同一個網路。</div>

    <div class="section-title">讓別台電腦同步到這裡</div>
    <div class="group">
      ${keys}
      <button class="row action" id="syKey" style="justify-content:center">${HDI18N.h("產生配對碼")}</button>
    </div>
    <div class="section-foot">在這台產生配對碼，貼到另一台 HomeDrop 的「新增同步」。這邊不需要 Pro，主動同步的那台需要。</div>`;
  if (quiet) scrollTo(0, y);
  $('#syAdd').onclick = () => (d.pro ? syncAddSheet(d) : proSheet());
  $('#syKey').onclick = () => syncKeySheet(d);
  view().querySelectorAll('[data-j]').forEach((b) => (b.onclick = () => {
    const j = d.jobs[+b.dataset.j];
    const act = (a) => async () => { try { await api('POST', '/api/admin/sync/job/act', { id: j.id, act: a }); toast(a === 'delete' ? '已移除同步' : a === 'pause' ? (""+HDI18N.t("已暫停")+"") : (""+HDI18N.t("開始同步")+"")); renderSync(true); } catch (e) { fail(e); } };
    const acts = [];
    if (j.status.state === 'confirm') acts.push({ label: `確認並同步（會刪除 ${j.status.pending_deletes} 個檔案，可從垃圾桶救回）`, run: act('run_force') });
    if (j.enabled) acts.push({ label: '立即同步', run: act('run') }, { label: '暫停同步', run: act('pause') });
    else acts.push({ label: '繼續同步', run: act('resume') });
    acts.push({ label: '移除這個同步', danger: true, run: () => confirmSheet('兩邊的檔案都會留著，只是不再自動同步', '移除同步', act('delete')) });
    actionSheet(`${j.share} ⇄ ${j.remote_name}`, acts);
  }));
  view().querySelectorAll('[data-k]').forEach((b) => (b.onclick = () => {
    const k = d.keys[+b.dataset.k];
    confirmSheet(`移除「${k.label}」的配對？那台電腦就不能再同步到這裡。`, '移除配對', async () => {
      try { await api('POST', '/api/admin/sync/key/delete', { id: k.id }); toast((""+HDI18N.t("已移除")+"")); renderSync(true); } catch (e) { fail(e); }
    });
  }));
  clearInterval(devicesTimer);
  devicesTimer = setInterval(() => (location.hash.startsWith('#/settings/sync') && !$('#sheet').classList.contains('on') ? renderSync(true) : null), 3000);
}

const shareSelect = (id, shares) => `<select id="${id}" style="flex:1;border:0;background:none;color:var(--text2);font-size:17px;text-align:right">${shares.map((s) => `<option>${esc(s)}</option>`).join('')}</select>`;

function syncAddSheet(d) {
  formSheet('新增同步', `
    <div class="group" style="margin-top:8px">
      <div class="row"><div style="width:120px">這台的資料夾</div>${shareSelect('syShare', d.shares)}</div>
    </div>
    <div class="section-title">${HDI18N.h("配對碼")}</div>
    <div class="group"><div class="row"><textarea id="syCode" rows="4" placeholder="HDSYNC1.…" autocapitalize="off" autocorrect="off" spellcheck="false" style="flex:1;border:0;background:none;font:14px ui-monospace,Menlo,monospace;resize:none;color:var(--text)"></textarea></div></div>
    <div class="section-foot">到另一台電腦的 HomeDrop：設定 → 多台電腦同步 →「產生配對碼」，複製後貼在這裡。兩邊資料夾裡原有的檔案會合併在一起，不會刪掉任何東西。</div>`, async (sh) => {
    const code = $('#syCode', sh).value.trim();
    if (!code) throw new Error('請貼上配對碼');
    toast('連線中…');
    const r = await api('POST', '/api/admin/sync/job', { share: $('#syShare', sh).value, code });
    toast(`已開始和「${r.remote_name}」同步`);
    setTimeout(() => renderSync(true), 400);
  }, (""+HDI18N.t("開始同步")+""));
}

function syncKeySheet(d) {
  formSheet((""+HDI18N.t("產生配對碼")+""), `
    <div class="group" style="margin-top:8px">
      <div class="row"><div style="width:120px">要同步的資料夾</div>${shareSelect('skShare', d.shares)}</div>
      <div class="row"><input class="left" id="skLabel" placeholder="另一台電腦的名字（例：公司的電腦）" maxlength="30"></div>
    </div>`, async (sh) => {
    const r = await api('POST', '/api/admin/sync/key', { share: $('#skShare', sh).value, label: $('#skLabel', sh).value.trim() });
    setTimeout(() => showSyncCode(r.code), 350);
    renderSync(true);
  }, '產生');
}

function showSyncCode(code) {
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>${HDI18N.h("配對碼")}</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body">
      <div class="group" style="padding:12px 16px"><div class="mono" style="background:none;padding:0;font-size:12px;word-break:break-all">${esc(code)}</div></div>
      <div class="group"><button class="row action" id="scCopy" style="justify-content:center">${I.copy.replace('<svg', '<svg width="20" height="20"')} 複製配對碼</button></div>
      <div class="section-foot">
        1. 把這段配對碼傳到另一台電腦（例如用訊息、AirDrop 傳給自己）<br>
        2. 在那台的 HomeDrop：設定 → 多台電腦同步 →「新增同步」，貼上<br>
        ⚠ 拿到配對碼的電腦可以讀寫這個資料夾，請不要傳給別人。不用了可以在這頁移除。
      </div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  $('#scCopy', sh).onclick = () => copyText(code);
}

// ───────── 相簿 ─────────
const PAGE = 240; // 一次畫幾張，捲到底再畫下一批

async function renderPhotos(parts) {
  if (!S.me.signed_in && !S.me.guest) return showLogin();
  if (!parts.length) {
    // 沒指定：只有一個分享就直接開，多個就讓使用者選
    let shares;
    try { shares = (await api('GET', '/api/shares')).shares; } catch (e) { return fail(e); }
    if (shares.length === 1 && !(S.me.local&&S.me.admin)) return go('#/photos/' + encodeURIComponent(shares[0].name));
    setNav({ title: (""+HDI18N.t("相簿")+"") });
    view().innerHTML = wbCard() + (shares.length
      ? `<div class="section-title">${HDI18N.h("選擇要瀏覽的分享")}</div><div class="group">${shares.map((x) => `<button class="row has-icon" data-s="${esc(x.name)}"><span class="ic ic-green">${I.image}</span><div class="grow">${esc(x.name)}</div>${I.chev}</button>`).join('')}</div>`
      : `<div class="empty">${I.emptyBox}<b>${HDI18N.h("沒有可瀏覽的分享")}</b></div>`);
    view().insertAdjacentHTML('beforeend',storageSources('photos'));bindStorageSources('photos');
    wbBind();
    view().querySelectorAll('[data-s]').forEach((b) => (b.onclick = () => go('#/photos/' + encodeURIComponent(b.dataset.s))));
    return;
  }
  S.photoPath = parts;
  const title = parts[parts.length - 1];
  const actions = [];
  if (S.canWrite || S.me.can_write) actions.push({ icon: I.shareOut, label: (""+HDI18N.t("建立分享連結")+""), run: () => linkSheet(parts) });
  const back = parts.length > 1 ? { label: parts[parts.length - 2], run: () => go('#/photos/' + parts.slice(0, -1).map(encodeURIComponent).join('/')) } : (S.me.local&&S.me.admin?{label:(""+HDI18N.t("相簿來源")+""),run:()=>go('#/photos')}:null);
  setNav({ title, back, actions });
  view().innerHTML = ("<div class=\"spinner\"></div><div class=\"empty\" style=\"padding-top:0\">"+HDI18N.h("正在整理照片…第一次會比較久")+"</div>");
  let d;
  try { d = await api('GET', '/api/photos?path=' + encodeURIComponent(vpath(parts))); } catch (e) { return fail(e); }
  if (S.tab !== 'photos' || S.photoPath !== parts) return;
  const allItems = d.items.map((x) => ({ name: x.p.split('/').pop(), parts: [...parts, ...x.p.split('/')], t: x.t, v: x.v, size: x.s, dir: false }));
  let items = allItems;
  if (!items.length) {
    view().innerHTML = wbCard() + `<div class="empty">${I.image.replace('<svg', '<svg width="64" height="64" style="stroke-width:1.5;color:#c4c4c7"')}<b>${HDI18N.h("這裡還沒有照片或影片")}</b>${S.canWrite || S.me.can_upload ? '到「檔案」上傳，或用上面的「備份照片」' : ''}</div>`;
    wbBind();
    return;
  }
  const nV = items.filter((x) => x.v).length;
  view().innerHTML = wbCard() + `<div class="photo-filter"><label>${HDI18N.h("瀏覽方式")}<select id="photoFilter"><option value="all">${HDI18N.h("所有照片與影片")}</option><option value="memory">${HDI18N.h("歷年今日")}</option><option value="images">${HDI18N.h("只顯示照片")}</option><option value="videos">${HDI18N.h("只顯示影片")}</option></select></label><button class="btn gray" id="photoMap">${HDI18N.h("照片地圖")}</button>${S.me.local&&S.me.admin&&S.me.pro?("<button class=\"btn gray\" id=\"photoDuplicates\">"+HDI18N.h("找重複照片")+"</button>"):''}</div><div id="duplicateResults"></div><div id="photoSummary" class="section-foot" style="margin:0 4px 10px">${items.length - nV} 張照片${nV ? `・${nV} 部影片` : ''}・依拍攝時間排列</div><div id="tl"></div><div id="more" style="height:40px"></div>`;
  wbBind();
  const tl = $('#tl');
  let shown = 0, lastMonth = '', grid = null;
  const month = (t) => { const x = new Date(t * 1000); return `${x.getFullYear()} 年 ${x.getMonth() + 1} 月`; };
  const drawMore = () => {
    const end = Math.min(items.length, shown + PAGE);
    for (let i = shown; i < end; i++) {
      const it = items[i];
      const m = month(it.t);
      if (m !== lastMonth) {
        lastMonth = m;
        const h = document.createElement('div');
        h.className = 'section-title';
        h.style.margin = '18px 4px 8px';
        h.textContent = m;
        tl.appendChild(h);
        grid = document.createElement('div');
        grid.className = 'grid photo-grid';
        tl.appendChild(grid);
      }
      const b = document.createElement('button');
      b.className = 'cell thumb';
      b.dataset.src = thumbUrl(it.parts);
      b.dataset.i = i;
      b.innerHTML = `<span class="ic ic-${it.v ? 'video' : 'image'}">${it.v ? I.video : I.image}</span>${it.v ? '<b class="vbadge">▶</b>' : ''}`;
      b.onclick = () => viewer(items, it);
      grid.appendChild(b);
    }
    shown = end;
    lazyThumbs(tl);
    if (shown >= items.length) moreObs.disconnect();
  };
  const moreObs = new IntersectionObserver((en) => en[0].isIntersecting && drawMore(), { rootMargin: '600px' });
  drawMore();
  moreObs.observe($('#more'));
  $('#photoFilter').onchange=()=>{
    const choice=$('#photoFilter').value, now=new Date();
    items=allItems.filter(it=>{
      const dt=new Date(it.t*1000);
      return choice==='all'||choice==='images'&&!it.v||choice==='videos'&&it.v||
        choice==='memory'&&dt.getFullYear()<now.getFullYear()&&dt.getMonth()===now.getMonth()&&dt.getDate()===now.getDate();
    });
    moreObs.disconnect();tl.innerHTML='';shown=0;lastMonth='';grid=null;
    $('#photoSummary').textContent=items.length+' 個項目 · '+(choice==='memory'?'歷年同月同日':'依拍攝時間排列');
    if(items.length){drawMore();moreObs.observe($('#more'));}
    else tl.innerHTML='<div class="empty">這個分類目前沒有照片或影片</div>';
  };
  $('#photoMap').onclick=()=>showPhotoMap(parts,allItems);
  if($('#photoDuplicates'))$('#photoDuplicates').onclick=async()=>{
    const result=$('#duplicateResults'),btn=$('#photoDuplicates');
    const mapBtn=$('#photoMap');if(mapBtn)mapBtn.disabled=true;
    btn.disabled=true;result.innerHTML='<div class="group"><div class="row sub">正在比對照片內容，不會修改原始檔案…</div></div>';
    try{
      const d=await api('GET','/api/admin/photo-duplicates?path='+encodeURIComponent(vpath(parts)));
      if(!document.body.contains(result))return;
      result.innerHTML=`<div class="section-title">${HDI18N.h("重複照片檢查")}</div><div class="section-foot">共找到 ${d.groups.length} 組完全相同的檔案。檢查不會刪除照片。${d.partial?' 本次為部分結果（檔案數、讀取限制或無法讀取）；可選較小的資料夾重試。':''}</div>`+
        d.groups.map(g=>`<div class="group"><div class="row sub">${g.paths.length} 份 · 每份 ${fmtSize(g.size)}</div>${g.paths.map((p,i)=>`<button class="row duplicate-file" data-path="${esc(p)}"><span class="ic ic-image">${I.image}</span><div class="grow"><div class="name">${esc(p.split('/').pop())}</div><div class="sub">${esc(p)}</div></div>${I.chev}</button>`).join('')}</div>`).join('')+'<button class="btn gray" id="duplicateClose">關閉檢查結果</button>';
      result.querySelectorAll('[data-path]').forEach(b=>b.onclick=()=>{
        const it=allItems.find(x=>x.parts.join('/')===[...parts,...b.dataset.path.split('/')].join('/'));
        if(it)viewer(allItems,it);
        else toast('請重新開啟相簿後再檢視');
      });
      $('#duplicateClose').onclick=()=>{result.innerHTML=''};
    }catch(e){if(document.body.contains(result))result.textContent=e.message;}
    finally{btn.disabled=false;if(mapBtn)mapBtn.disabled=false;}
  };
}

function openPhotoMap(lat,lon){
  if(!Number.isFinite(lat)||!Number.isFinite(lon)||Math.abs(lat)>90||Math.abs(lon)>180)return;
  window.open('https://www.google.com/maps/search/?api=1&query='+encodeURIComponent(lat+','+lon),'_blank','noopener,noreferrer');
}
async function showPhotoMap(parts,photos){
  const btn=$('#photoMap');if(!btn)return;
  btn.disabled=true;const dup=$('#photoDuplicates');if(dup)dup.disabled=true;
  const result=$('#duplicateResults');result.innerHTML='<div class="group"><div class="row sub">正在讀取照片 GPS 位置…</div></div>';
  try{
    const d=await api('GET','/api/photos/map?path='+encodeURIComponent(vpath(parts)));
    if(!result.isConnected)return;
    const groups=new Map();
    for(const it of d.items){if(!Number.isFinite(it.lat)||!Number.isFinite(it.lon))continue;const k=it.lat.toFixed(2)+','+it.lon.toFixed(2);if(!groups.has(k))groups.set(k,{lat:it.lat,lon:it.lon,items:[]});groups.get(k).items.push(it)}
    const rows=[...groups.values()];
    result.innerHTML=`<section class="location-panel"><div class="section-title">${HDI18N.h("照片位置")}</div><p class="sub">找到 ${d.items.length} 張含 GPS 的照片，約 ${rows.length} 個位置。${d.partial?' 本次為部分結果；可選較小資料夾重試。':''} 經緯度在本機整理，點選 Google 地圖才會送出該位置。</p>${rows.length?'<div class="location-plot" id="locationPlot" aria-label="照片位置分布"></div><div id="locationSelected"></div><div class="group" id="locationList"></div>':("<div class=\"empty\">"+HDI18N.h("沒有含 GPS 的照片")+"</div>")}<button class="btn gray" id="locationClose">${HDI18N.h("關閉照片地圖")}</button></section>`;
    $('#locationClose').onclick=()=>result.innerHTML='';
    if(!rows.length)return;
    const plot=$('#locationPlot'),list=$('#locationList'),selected=$('#locationSelected');
    const minLat=Math.min(...rows.map(x=>x.lat)),maxLat=Math.max(...rows.map(x=>x.lat)),minLon=Math.min(...rows.map(x=>x.lon)),maxLon=Math.max(...rows.map(x=>x.lon));
    const select=(i)=>{
      const g=rows[i];selected.innerHTML=`<div class="group"><div class="row"><div class="grow"><div class="name">${g.lat.toFixed(4)}, ${g.lon.toFixed(4)}</div><div class="sub">${g.items.length} 張照片</div></div><button class="link" id="externalMap">Google 地圖 ↗</button></div>${g.items.slice(0,30).map((it,k)=>`<button class="row" data-loc-photo="${k}"><div class="grow">${esc(it.p.split('/').pop())}</div>${I.chev}</button>`).join('')}</div>`;
      $('#externalMap').onclick=()=>openPhotoMap(g.lat,g.lon);
      selected.querySelectorAll('[data-loc-photo]').forEach(b=>b.onclick=()=>{const p=g.items[+b.dataset.locPhoto].p;const it=photos.find(x=>x.parts.join('/')===[...parts,...p.split('/')].join('/'));if(it)viewer(photos,it);else toast('請重新開啟相簿')});
      plot.querySelectorAll('button').forEach((b,k)=>b.classList.toggle('selected',k===i));
    };
    rows.forEach((g,i)=>{
      const dot=document.createElement('button');dot.type='button';dot.title=g.lat.toFixed(4)+', '+g.lon.toFixed(4);dot.textContent=g.items.length;dot.style.left=(maxLon===minLon?50:8+84*(g.lon-minLon)/(maxLon-minLon))+'%';dot.style.top=(maxLat===minLat?50:8+84*(maxLat-g.lat)/(maxLat-minLat))+'%';dot.onclick=()=>select(i);plot.appendChild(dot);
    });
    list.innerHTML=rows.map((g,i)=>`<button class="row" data-loc="${i}"><div class="grow">${g.lat.toFixed(4)}, ${g.lon.toFixed(4)}<div class="sub">${g.items.length} 張照片</div></div>${I.chev}</button>`).join('');
    list.querySelectorAll('[data-loc]').forEach(b=>b.onclick=()=>select(+b.dataset.loc));select(0);
  }catch(e){if(result.isConnected)result.textContent=e.message}
  finally{btn.disabled=false;if(dup)dup.disabled=false}
}
// ───────── 分享連結 ─────────
function linkSheet(parts) {
  const sh = formSheet((""+HDI18N.t("建立分享連結")+""), `
    <div class="section-foot" style="margin:6px 4px 12px">拿到連結的人<b>不用帳號</b>就能看、下載「${esc(parts[parts.length - 1])}」裡的照片和檔案（不能上傳或刪除）。要在同一個 Wi-Fi 才打得開。</div>
    <div class="group"><div class="row"><div style="width:70px">${HDI18N.h("名稱")}</div><input class="left" id="ln" value="${esc(parts[parts.length - 1])}"></div></div>
    <div class="section-title">${HDI18N.h("有效期限")}</div>
    <div class="segmented" id="ld">${[[1, '1 天'], [7, '7 天'], [30, '30 天'], [0, (""+HDI18N.t("不過期")+"")]].map(([v, l]) => `<button type="button" data-d="${v}" class="${v === 7 ? 'on' : ''}">${l}</button>`).join('')}</div>
    ${proLinkOptions()}
  `, async (sh) => {
    const days = +$('#ld .on', sh).dataset.d;
    const r = await api('POST', '/api/links', { path: vpath(parts), days, label: $('#ln', sh).value.trim(), ...readProOptions(sh) });
    setTimeout(() => showLink(r.url, r.link.label, r.link.expires), 350);
  }, (""+HDI18N.t("建立")+""));
  sh.querySelectorAll('#ld button').forEach((b) => (b.onclick = () => sh.querySelectorAll('#ld button').forEach((x) => x.classList.toggle('on', x === b))));
  bindProOptions(sh);
}

// ───────── 收件連結（Pro）─────────
function requestSheet(parts) {
  if (!S.me.pro) return proSheet();
  const folder = parts[parts.length - 1];
  const sh = formSheet('建立收件連結', `
    <div class="section-foot" style="margin:6px 4px 12px">拿到連結的人<b>不用帳號</b>就能把檔案傳到「${esc(folder)}」。他們<b>看不到</b>資料夾裡的任何檔案，每個人傳的會放在各自的子資料夾。要在同一個 Wi-Fi 才打得開。</div>
    <div class="group">
      <div class="row"><div style="width:70px">標題</div><input class="left" id="rn" placeholder="例：請上傳婚禮照片" value="請上傳檔案"></div>
      <div class="row" style="align-items:flex-start"><div style="width:70px;padding-top:2px">說明</div><textarea id="rm" rows="3" placeholder="選填，例：請在週五前上傳，檔名寫上你的名字" style="flex:1;border:0;background:none;color:var(--text);font:inherit;font-size:17px;resize:vertical;outline:none"></textarea></div>
    </div>
    <div class="section-title">${HDI18N.h("有效期限")}</div>
    <div class="segmented" id="rd">${[[1, '1 天'], [7, '7 天'], [30, '30 天'], [0, (""+HDI18N.t("不過期")+"")]].map(([v, l]) => `<button type="button" data-d="${v}" class="${v === 7 ? 'on' : ''}">${l}</button>`).join('')}</div>
    <div class="section-title">收件設定</div>
    <div class="group">
      <div class="row"><div class="grow">要求對方留名字<div class="sub">檔案會依名字分資料夾，比較好整理</div></div>${sw('rask', true)}</div>
      <div class="row"><div style="width:120px">單檔大小上限</div><select id="rmax" style="flex:1;border:0;background:none;color:var(--text2);font-size:17px;text-align:right">
        ${[[0, (""+HDI18N.t("不限")+"")], [100, '100 MB'], [1024, '1 GB'], [10240, '10 GB']].map(([v, l]) => `<option value="${v}">${l}</option>`).join('')}</select></div>
      <div class="row"><div style="width:120px">最多收幾個檔案</div><select id="rcnt" style="flex:1;border:0;background:none;color:var(--text2);font-size:17px;text-align:right">
        ${[[0, (""+HDI18N.t("不限")+"")], [10, '10 個'], [50, '50 個'], [200, '200 個'], [1000, '1000 個']].map(([v, l]) => `<option value="${v}">${l}</option>`).join('')}</select></div>
      <div class="row"><div style="width:96px">${HDI18N.h("密碼")}</div><input class="left" id="rpw" type="password" autocomplete="new-password" placeholder="${HDI18N.h("不設定")}"></div>
      <div class="row"><div class="grow">收到檔案時通知我<div class="sub">在這台電腦跳出通知</div></div>${sw('rnotify', true)}</div>
    </div>
    <div class="section-foot">收滿指定的檔案數，或過了期限，連結就會自動關閉。</div>
  `, async (sh) => {
    const r = await api('POST', '/api/links', {
      kind: 'request', path: vpath(parts), days: +$('#rd .on', sh).dataset.d,
      label: $('#rn', sh).value.trim(), message: $('#rm', sh).value.trim(), ask_name: $('#rask', sh).checked,
      max_file_mb: +$('#rmax', sh).value || null, max_uploads: +$('#rcnt', sh).value || null,
      password: $('#rpw', sh).value, notify: $('#rnotify', sh).checked,
    });
    setTimeout(() => showLink(r.url, r.link.label, r.link.expires, true), 350);
  }, (""+HDI18N.t("建立")+""));
  sh.querySelectorAll('#rd button').forEach((b) => (b.onclick = () => sh.querySelectorAll('#rd button').forEach((x) => x.classList.toggle('on', x === b))));
}

const PRO = '<span class="pro-badge">PRO</span>';

const UPD_NOTE = {
  notify: (""+HDI18N.t("有新版時只會通知你，按了才更新。檢查時只詢問 GitHub 最新版本，不會送出帳號、檔案或裝置資料。")+""),
  click: (""+HDI18N.t("按一下就會下載、檢查、換成新版並重新啟動，不用自己安裝。新版打不開會自動換回舊版。")+""),
  auto: (""+HDI18N.t("每天檢查一次，有新版就在沒有人傳檔時自動更新並重新啟動。新版打不開會自動換回舊版。")+""),
};

/** 顯示更新進度，直到新版重新啟動 */
function watchUpdate(version) {
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>${HDI18N.h("更新 HomeDrop")}</b><span></span></div>
    <div class="form-body" style="text-align:center;padding-bottom:30px"><div class="spinner" id="uspin"></div><div id="ust">${HDI18N.h("準備中…")}</div></div>`, 'form');
  const say = (t) => { const el = $('#ust', sh); if (el) el.textContent = t; };
  const text = { wait: (""+HDI18N.t("等待檔案傳完…")+""), install: (""+HDI18N.t("正在換成新版…")+""), restart: (""+HDI18N.t("重新啟動中…")+"") };
  let gone = 0;
  const started = Date.now();
  const tick = async () => {
    if (!sh.isConnected) return;
    try {
      const u = await fetch('/api/update').then((r) => r.json());
      const p = u.progress || {};
      if (u.current === version) { say(`已更新到 v${version}`); return setTimeout(() => location.reload(), 1200); }
      const bad = p.phase === 'error' ? p.error : (gone && !p.phase && u.last && !u.last.ok) ? u.last.message : '';
      if (bad) { $('#uspin', sh)?.remove(); return say(`更新沒有成功：${bad}`); }
      say(p.phase === 'download' ? `下載中 ${p.total ? Math.floor(p.done / p.total * 100) : 0}%` : text[p.phase] || (""+HDI18N.t("重新啟動中…")+""));
    } catch {
      gone++;
      say((""+HDI18N.t("重新啟動中…")+""));
    }
    if (Date.now() - started > 1800e3) return say('更新花太久了，請重新打開 HomeDrop 看看');
    setTimeout(tick, 1000);
  };
  tick();
}

/** 分享連結的 Pro 選項（沒有 Pro 時看得到但不能用，點了會介紹升級） */
function proLinkOptions(cur = {}) {
  const pro = S.me.pro;
  return `
    <div class="section-title">進階保護 ${pro ? '' : PRO}</div>
    <div class="group ${pro ? '' : 'pro-locked'}" id="proOpts">
      <div class="row"><div style="width:96px">${HDI18N.h("密碼")}</div><input class="left" id="lpw" type="password" autocomplete="new-password" placeholder="${cur.locked ? '已設定，留空不變' : (""+HDI18N.t("不設定")+"")}" ${pro ? '' : 'disabled'}></div>
      <div class="row"><div style="width:96px">下載次數</div><select id="lmax" ${pro ? '' : 'disabled'} style="flex:1;border:0;background:none;color:var(--text2);font-size:17px;text-align:right">
        ${[[0, (""+HDI18N.t("不限")+"")], [1, '1 次'], [3, '3 次'], [5, '5 次'], [10, '10 次'], [30, '30 次']].map(([v, l]) => `<option value="${v}" ${(cur.max_downloads || 0) === v ? 'selected' : ''}>${l}</option>`).join('')}
      </select></div>
      <div class="row"><div class="grow">有人下載時通知我<div class="sub">在這台電腦跳出通知</div></div>${sw('lnotify', !!cur.notify, !pro)}</div>
    </div>
    <div class="section-foot">${pro ? '下載次數用完，連結就自動失效。只看預覽不算下載。' : '密碼保護、下載次數上限、下載通知是 HomeDrop Pro 的功能。'}</div>`;
}
function readProOptions(sh) {
  if (!S.me.pro) return {};
  return { password: $('#lpw', sh).value, max_downloads: +$('#lmax', sh).value || null, notify: $('#lnotify', sh).checked };
}
function bindProOptions(sh) {
  const box = $('#proOpts', sh);
  if (box && !S.me.pro) box.onclick = () => proSheet();
}

/** 升級說明 */
function proSheet() {
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>HomeDrop Pro</b><button class="x">${HDI18N.h("關閉")}</button></div>
    <div class="form-body">
      <div style="text-align:center;margin:6px 0 18px"><img src="/icon.svg" alt="" style="width:64px;height:64px;border-radius:15px"><div style="font-size:22px;font-weight:700;margin-top:8px">${HDI18N.h("升級 HomeDrop Pro")}</div><div class="sub" style="color:var(--text2)">${HDI18N.h("免費版的功能全部保留，Pro 再多這些：")}</div></div>
      <div class="group">
        <div class="row has-icon"><span class="ic ic-green">${I.image}</span><div class="grow">${HDI18N.h("相簿雙重備份")}<div class="sub">${HDI18N.h("將指定本機相簿備份至 Google Drive，不刪除原檔")}</div></div></div>
        <div class="row has-icon"><span class="ic ic-green">${I.image}</span><div class="grow">${HDI18N.h("重複照片檢查")}<div class="sub">${HDI18N.h("找出完全相同的照片，由你決定是否整理")}</div></div></div>
        <div class="row has-icon"><span class="ic ic-indigo">${I.drive}</span><div class="grow">${HDI18N.h("外接硬碟自動備份")}<div class="sub">${HDI18N.h("插上硬碟就自動備份，檔案改壞、刪錯都找得回舊版本")}</div></div></div>
        <div class="row has-icon"><span class="ic ic-indigo">${I.sync}</span><div class="grow">${HDI18N.h("多台電腦資料夾同步")}<div class="sub">${HDI18N.h("家裡和公司的電腦，指定的資料夾自動保持一樣")}</div></div></div>
        <div class="row has-icon"><span class="ic ic-indigo">${I.inbox}</span><div class="grow">${HDI18N.h("收件連結")}<div class="sub">${HDI18N.h("別人不用帳號就能傳檔案給你，例如收客戶資料、收作業、收活動照片")}</div></div></div>
        <div class="row has-icon"><span class="ic ic-orange">${I.lock}</span><div class="grow">${HDI18N.h("分享連結加密碼")}<div class="sub">${HDI18N.h("知道密碼的人才看得到")}</div></div></div>
        <div class="row has-icon"><span class="ic ic-teal">${I.download}</span><div class="grow">${HDI18N.h("限制下載次數")}<div class="sub">${HDI18N.h("下載完指定次數，連結自動失效")}</div></div></div>
        <div class="row has-icon"><span class="ic ic-pink">${I.phone}</span><div class="grow">${HDI18N.h("有人下載時通知你")}<div class="sub">${HDI18N.h("誰、什麼時候、下載了哪個檔案")}</div></div></div>
      </div>
      <div class="section-foot" style="text-align:center;margin-top:12px">${HDI18N.h("Gumroad 購買碼需要網路驗證；既有 HDPRO 離線授權與免費功能不受影響。")}</div>
      <div class="group" style="margin-top:14px;padding:12px 16px;text-align:center;font-size:14px;color:var(--text2)"><a href="https://mic1491.github.io/homedrop/#pricing" target="_blank" rel="noopener">${HDI18N.h("到官方網站查看購買方式")}</a>・已有有效授權碼可直接啟用。</div>
      ${S.me.admin ? `<div class="group" style="margin-top:20px"><button class="row action" id="pEnter" style="justify-content:center">${I.lock.replace('<svg', '<svg width="20" height="20"')} ${HDI18N.h("我有授權碼")}</button></div>` : ("<div class=\"section-foot\" style=\"text-align:center\">"+HDI18N.h("請聯絡管理員升級。")+"</div>")}
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  const e = $('#pEnter', sh);
  if (e) e.onclick = () => { closeSheet(); setTimeout(enterLicense, 350); };
}

function enterLicense() {
  formSheet((""+HDI18N.t("輸入授權碼")+""), `
    <div class="group" style="margin-top:8px"><div class="row"><input class="left" id="lk" placeholder="${HDI18N.h("Gumroad / HDPRO 授權碼")}" autocapitalize="off" autocorrect="off" spellcheck="false"></div></div>
    <div class="section-foot">${HDI18N.h("貼上 Gumroad 收據或下載頁的完整授權碼；每次啟動需連網驗證，當次執行暫時斷線最多保留 24 小時。既有 HDPRO 授權仍可完全離線驗證。")}</div>`, async (sh) => {
    const r = await api('POST', '/api/admin/license', { key: $('#lk', sh).value.trim() });
    await loadMe();
    toast(`已啟用 Pro（${r.email}）`);
    if (S.tab === 'settings') renderSettings();
  }, (""+HDI18N.t("啟用")+""));
}

/** 單一檔案的 QR Code：對方掃了就能下載這個檔案，1 天後失效 */
async function fileQr(parts) {
  let r;
  try { r = await api('POST', '/api/links', { kind: 'file', path: vpath(parts), days: 1 }); } catch (e) { return fail(e); }
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>${HDI18N.h("掃描下載")}</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body" style="text-align:center">
      <div class="name" style="margin:2px 0 8px;word-break:break-all;white-space:normal">${esc(parts[parts.length - 1])}</div>
      <img src="/api/qr?text=${encodeURIComponent(r.url)}" alt="QR Code" style="width:min(260px,70vw);aspect-ratio:1;border-radius:12px;background:#fff;padding:6px;margin:0 auto 12px;display:block">
      <div class="section-foot" style="margin:0 0 14px">${HDI18N.h("用手機相機掃描就能下載，不用帳號。")}<br>${HDI18N.h("要連同一個 Wi-Fi，1 天內有效。")}</div>
      <div class="group"><button class="row action" id="qcopy" style="justify-content:center">${HDI18N.h("複製連結")}</button>
      <button class="row danger" id="qstop" style="justify-content:center">${HDI18N.h("停止分享")}</button></div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  $('#qcopy', sh).onclick = () => copyText(r.url);
  $('#qstop', sh).onclick = async () => {
    try { await api('POST', '/api/links/delete', { token: r.link.token }); closeSheet(); toast((""+HDI18N.t("已停止分享")+"")); } catch (e) { fail(e); }
  };
}

function showLink(url, label, expires, request) {
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>${esc(label)}</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body" style="text-align:center">
      <img src="/api/qr?text=${encodeURIComponent(url)}" alt="" style="width:200px;height:200px;border-radius:10px;background:#fff;padding:4px;margin:6px auto 10px;display:block">
      <div class="mono" style="display:inline-block;margin-bottom:8px">${esc(url)}</div>
      <div class="section-foot" style="margin:0 0 14px">${expires ? `${new Date(expires * 1000).toLocaleDateString(HDI18N.lang)} 到期` : (""+HDI18N.t("不會過期")+"")}・${request ? '對方掃 QR Code 或打開連結就能傳檔案給你' : '對方掃 QR Code 或打開連結就能看'}</div>
      <div class="group"><button class="row action" id="lcopy" style="justify-content:center">${I.copy.replace('<svg', '<svg width="20" height="20"')} ${HDI18N.h("複製連結")}</button></div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  $('#lcopy', sh).onclick = () => copyText(url);
}

function editLinkSheet(l) {
  const sh = formSheet(l.label, proLinkOptions(l), async (sh) => {
    const o = readProOptions(sh);
    const body = { token: l.token, max_downloads: o.max_downloads || 0, notify: o.notify };
    if (o.password) body.password = o.password;
    await api('POST', '/api/links/update', body);
    toast((""+HDI18N.t("已更新")+""));
    renderLinks();
  }, (""+HDI18N.t("儲存")+""));
  bindProOptions(sh);
}

async function renderLinks() {
  setNav({ title: (""+HDI18N.t("分享與收件連結")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/links'); } catch (e) { return fail(e); }
  const stat = (l) => l.kind === 'request'
    ? `收到 ${l.uploads}${l.max_uploads ? ' / ' + l.max_uploads : ''} 個檔案（${fmtSize(l.upload_bytes || 0)}）${l.last_access ? '・最近 ' + fmtDate(l.last_access) : ''}`
    : `瀏覽 ${l.views} 次・下載 ${l.downloads}${l.max_downloads ? ' / ' + l.max_downloads : ''} 次${l.last_access ? '・最近 ' + fmtDate(l.last_access) : ''}`;
  const kindIcon = (x) => x.link.kind === 'request' ? I.inbox : x.link.locked ? I.lock : I.shareOut;
  const kindColor = (x) => x.expired ? 'ic-gray' : x.link.kind === 'request' ? 'ic-indigo' : x.link.locked ? 'ic-orange' : 'ic-teal';
  view().innerHTML = d.links.length ? `<div class="group">${d.links.map((x, i) => `<button class="row has-icon" data-i="${i}"><span class="ic ${kindColor(x)}">${kindIcon(x)}</span><div class="grow"><div class="name">${esc(x.link.label)}${x.link.kind === 'request' ? ' <span class="sub" style="display:inline">・收件</span>' : x.link.kind === 'file' ? ' <span class="sub" style="display:inline">・單一檔案</span>' : ''}${x.link.locked && x.link.kind === 'request' ? ' 🔒' : ''}${x.link.notify ? ' 🔔' : ''}</div><div class="sub">/${esc(x.link.share)}${x.link.rel ? '/' + esc(x.link.rel) : ''}・${esc(x.link.by)} 建立・${x.expired ? '已失效' : x.link.expires ? new Date(x.link.expires * 1000).toLocaleDateString(HDI18N.lang) + ' 到期' : (""+HDI18N.t("不過期")+"")}</div><div class="sub">${stat(x.link)}</div></div>${I.chev}</button>`).join('')}</div>
    <div class="section-foot">在「檔案」裡的資料夾選單可以建立新的分享連結或收件連結。</div>`
    : `<div class="empty">${I.shareOut.replace('<svg', '<svg width="64" height="64" style="stroke-width:1.5;color:#c4c4c7"')}<b>還沒有分享連結</b>在資料夾的選單選「建立分享連結」或「建立收件連結」</div>`;
  view().querySelectorAll('[data-i]').forEach((b) => (b.onclick = () => {
    const x = d.links[+b.dataset.i];
    actionSheet(x.link.label, [
      ...(x.expired ? [] : [{ label: '顯示連結與 QR Code', icon: I.shareOut, run: () => showLink(x.url, x.link.label, x.link.expires, x.link.kind === 'request') }]),
      ...(x.link.kind === 'request'
        ? [{ label: '打開收件資料夾', icon: I.folder, run: () => goPath([x.link.share, ...x.link.rel.split('/').filter(Boolean)]) }]
        : [{ label: S.me.pro ? '密碼、下載次數、通知' : '加上密碼、下載限制（PRO）', icon: I.lock, run: () => (S.me.pro ? editLinkSheet(x.link) : proSheet()) }]),
      ...(x.link.locked ? [{ label: '移除密碼', icon: I.lock, run: async () => {
        try { await api('POST', '/api/links/update', { token: x.link.token, password: '' }); toast('已移除密碼'); renderLinks(); } catch (e) { fail(e); }
      } }] : []),
      { label: x.link.kind === 'request' ? '關閉收件連結' : '取消分享', icon: I.trash, danger: true, run: async () => {
        try { await api('POST', '/api/links/delete', { token: x.link.token }); toast('已取消，連結立即失效'); renderLinks(); } catch (e) { fail(e); }
      } },
    ]);
  }));
}

// ───────── 手機自動備份 ─────────
async function renderBackup() {
  setNav({ title: (""+HDI18N.t("手機自動備份")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  view().innerHTML = '<div class="spinner"></div>';
  let d, info;
  try { [d, info] = await Promise.all([api('GET', '/api/admin/backup'), api('GET', '/api/info')]); } catch (e) { return fail(e); }
  const where = d.backup.share ? `/${d.backup.share}/${d.backup.dir}` : '（還沒設定）';
  view().innerHTML = `
    <div class="section-foot" style="margin:4px 4px 14px;font-size:15px">手機拍的照片和影片，會自動存到這台電腦，並依<b>拍攝年份、月份</b>分好資料夾。同一張照片不會存兩次。</div>
    <div class="group">
      <button class="row has-icon" id="bWhere"><span class="ic ic-folder">${I.folder}</span><div class="grow">存到<div class="sub">${esc(where)}/裝置名稱/年/月</div></div>${I.chev}</button>
    </div>
    <div class="section-title">手機（${d.devices.length}）</div>
    <div class="group">
      ${d.devices.map((x) => `<button class="row has-icon" data-dev="${esc(x.name)}"><span class="ic ic-pink">${I.phone}</span><div class="grow"><div class="name">${esc(x.name)}</div><div class="sub">${x.last_seen ? `最近備份 ${fmtDate(x.last_seen)}` : '還沒備份過'}・已存 ${x.count} 個檔案</div></div>${I.chev}</button>`).join('')}
      <button class="row action" id="bAdd" ${d.backup.share ? '' : 'disabled style="opacity:.4"'}>${I.plus.replace('<svg', '<svg width="22" height="22"')} 新增一支手機</button>
    </div>
    <div class="section-foot">每支手機各有一把「備份金鑰」，只能用來上傳備份，看不到也刪不了任何檔案。手機遺失時在這裡移除就好。</div>
    <div class="section-title">也可以用現成的備份 App</div>
    <div class="group"><button class="row has-icon" id="bApps"><span class="ic ic-indigo">${I.globe}</span><div class="grow">PhotoSync、FolderSync 等<div class="sub">背景自動備份更完整，Android 推薦</div></div>${I.chev}</button></div>`;
  $('#bWhere').onclick = () => backupWhereSheet(d);
  const add = $('#bAdd');
  if (d.backup.share) add.onclick = () => prompt2('新增一支手機', '例：媽媽的 iPhone', '', async (name) => {
    if (!name) throw new Error((""+HDI18N.t("請輸入名稱")+""));
    const r = await api('POST', '/api/admin/backup/device', { name });
    setTimeout(() => backupGuide(r.name, r.key, info), 350);
    renderBackup();
  });
  view().querySelectorAll('[data-dev]').forEach((b) => (b.onclick = () => actionSheet(b.dataset.dev, [
    { label: '移除這支手機（已備份的檔案保留）', icon: I.trash, danger: true, run: async () => {
      try { await api('POST', '/api/admin/backup/device/delete', { name: b.dataset.dev }); toast('已移除，這支手機無法再備份'); renderBackup(); } catch (e) { fail(e); }
    } },
  ])));
  $('#bApps').onclick = () => backupAppsGuide(d, info);
}

function backupWhereSheet(d) {
  const sh = formSheet('備份存到哪裡', `
    <div class="group" style="margin-top:8px">
      <div class="row"><div style="width:80px">${HDI18N.h("分享")}</div><select id="bs" style="flex:1;border:0;background:none;text-align:right;color:var(--text2);font-size:17px">${d.shares.map((x) => `<option ${x === d.backup.share ? 'selected' : ''}>${esc(x)}</option>`).join('')}</select></div>
      <div class="row"><div style="width:80px">${HDI18N.h("資料夾")}</div><input class="left" id="bd" value="${esc(d.backup.dir || '手機備份')}"></div>
    </div>
    <div class="section-foot">備份會放在「分享/資料夾/手機名稱/年/月」。</div>`, async (sh) => {
    await api('POST', '/api/admin/backup', { share: $('#bs', sh).value, dir: $('#bd', sh).value.trim() });
    toast((""+HDI18N.t("已儲存")+""));
    renderBackup();
  });
  return sh;
}

/** 新增手機後：顯示金鑰與 iPhone「捷徑」設定步驟 */
function backupGuide(name, key, info) {
  const base = info.primary;
  const url = `${base}/api/backup?key=${key}`;
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>設定「${esc(name)}」</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body">
      <div class="group" style="padding:12px 16px;font-size:14px;line-height:1.55;background:color-mix(in srgb, var(--orange) 14%, var(--card))">⚠ 這個備份網址只會顯示這一次，請現在設定好（忘記了就移除這支手機、重新新增）。</div>
      <div class="section-title">備份網址</div>
      <div class="group">
        <div class="row"><div class="grow"><div class="mono" style="background:none;padding:0;font-size:12px;word-break:break-all">${esc(url)}</div></div></div>
        <button class="row action" id="gcopy" style="justify-content:center">${I.copy.replace('<svg', '<svg width="20" height="20"')} 複製備份網址</button>
      </div>
      <div class="section-foot">可以把這個網址傳到手機上（例如用 AirDrop 或訊息傳給自己），手機上直接貼上比較方便。</div>
      <div class="section-title">iPhone：用內建「捷徑」App 自動備份（約 3 分鐘）</div>
      <div class="group"><ol class="steps">
        <li>${HDI18N.h("打開")}<b>「捷徑」</b>App → 下方<b>「自動化」</b>→ 右上 <b>＋</b></li>
        <li>選<b>「充電器」</b>→ 勾<b>「已連接」</b>→ 選<b>「立即執行」</b>→ 下一步 →<b>「新增空白自動化」</b></li>
        <li>加入動作<b>「尋找照片」</b>→ 加入篩選條件：<b>「加入日期」「在過去」「1 天」</b></li>
        <li>加入動作<b>「重複每個項目」</b>（重複的對象選上一步的「照片」）</li>
        <li>在「重複」裡面加入<b>「取得 URL 的內容」</b>：
          <br>・URL：貼上上面的<b>備份網址</b>
          <br>・方法：<b>PUT</b>
          <br>・要求本文：<b>${HDI18N.h("檔案")}</b>，檔案選<b>「重複項目」</b></li>
        <li>完成！之後<b>每天手機充電時</b>，會自動把最近一天的新照片、影片存到這台電腦</li>
      </ol></div>
      <div class="section-foot">
        ・手機要連在家裡的 Wi-Fi，這台電腦也要開著。<br>
        ・重複傳到的照片會自動跳過，不會存兩份；想補備份更早的照片，把「1 天」改大（例如 30 天）手動執行一次即可。<br>
        ${info.https ? '・已開啟安全連線：這支 iPhone 要先安裝過信任（「連線」頁的設定 QR Code）。<br>' : ''}
        ・iPhone 會在背景限制執行時間，一次照片很多時可能分幾次才傳完。
      </div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  $('#gcopy', sh).onclick = () => copyText(url);
}

function backupAppsGuide(d, info) {
  const dav = `${info.primary}/dav/${encodeURIComponent(d.backup.share || '分享名稱')}`;
  const sh = openSheet(`
    <div class="grabber"></div>
    <div class="form-head"><span></span><b>用備份 App</b><button class="x">${HDI18N.h("完成")}</button></div>
    <div class="form-body">
      <div class="section-foot" style="margin:4px 4px 12px;font-size:15px">支援「WebDAV」的備份 App 都能直接備份到 HomeDrop，而且可以在背景自動執行。</div>
      <div class="group">
        <div class="row"><div class="grow">伺服器位址<div class="sub mono" style="background:none;padding:0;word-break:break-all">${esc(dav)}</div></div></div>
        <button class="row action" id="acopy" style="justify-content:center">${I.copy.replace('<svg', '<svg width="20" height="20"')} 複製位址</button>
      </div>
      <div class="section-title">設定方式</div>
      <div class="group"><ol class="steps">
        <li>在「設定 → 帳號」幫這支手機建立一個<b>「可編輯」</b>帳號（例：媽媽手機）</li>
        <li>在備份 App 新增 <b>WebDAV</b> 目的地，填入上面的位址、帳號、密碼</li>
        <li>目的資料夾選「${esc(d.backup.dir || '手機備份')}」，打開<b>自動備份 / 只傳新檔案</b></li>
      </ol></div>
      <div class="section-title">推薦的 App</div>
      <div class="group" style="font-size:15px">
        <div class="row"><div class="grow"><b>PhotoSync</b>（iPhone、Android）<div class="sub">專門備份照片，可設定回家自動備份（部分功能付費）</div></div></div>
        <div class="row"><div class="grow"><b>FolderSync</b>（Android）<div class="sub">可設定排程與只在 Wi-Fi 下同步</div></div></div>
      </div>
      <div class="section-foot">這些是其他公司的 App，功能與價格以各 App 商店頁面為準。${info.https ? '已開啟安全連線：手機要先安裝信任。' : ''}</div>
    </div>`, 'form');
  $('.x', sh).onclick = closeSheet;
  $('#acopy', sh).onclick = () => copyText(dav);
}

// ───────── 診斷紀錄 ─────────
async function renderDiag() {
  setNav({ title: (""+HDI18N.t("診斷紀錄")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/admin/diag'); } catch (e) { return fail(e); }
  const color = (l) => (/\[錯誤\]|\[當機\]/.test(l) ? 'var(--red)' : /\[警告\]/.test(l) ? 'var(--orange)' : 'var(--text)');
  view().innerHTML = `
    <div class="group">
      <a class="row action" href="/api/admin/diag/file" download style="text-decoration:none">${I.download.replace('<svg', '<svg width="20" height="20"')} 匯出紀錄檔</a>
      ${S.me.local ? `<button class="row action" id="dReveal">${I.finder.replace('<svg', '<svg width="20" height="20"')} ${S.me.os === 'windows' ? (""+HDI18N.t("在檔案總管中顯示")+"") : (""+HDI18N.t("在 Finder 中顯示")+"")}</button>` : ''}
      <button class="row danger" id="dClear">清除紀錄</button>
    </div>
    <div class="section-foot">記錄程式啟動、錯誤、當機、HTTPS 與網路狀態。不含密碼與檔案內容。紅色是錯誤、橘色是警告。</div>
    <div class="section-title">最近 ${d.lines.length} 筆（新的在上）</div>
    <div class="group" style="padding:10px 14px;font:12px/1.6 ui-monospace,Menlo,monospace;overflow-x:auto">
      ${d.lines.length ? d.lines.map((l) => `<div style="color:${color(l)};white-space:pre-wrap;word-break:break-all">${esc(l)}</div>`).join('') : '<div class="sub">目前沒有紀錄</div>'}
    </div>`;
  const r = $('#dReveal');
  if (r) r.onclick = () => api('POST', '/api/admin/diag/reveal').catch(fail);
  $('#dClear').onclick = () => confirmSheet('清除後無法復原', '清除診斷紀錄', async () => {
    try { await api('POST', '/api/admin/diag/clear'); toast('已清除'); renderDiag(); } catch (e) { fail(e); }
  });
}

// ───────── 影音解碼（FFmpeg） ─────────
// ───────── 桌面小雲朵 ─────────
async function renderPuff() {
  setNav({ title: (""+HDI18N.t("桌面小雲朵")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/admin/puff'); } catch (e) { return fail(e); }
  if (!location.hash.startsWith('#/settings/puff')) return;
  view().innerHTML = `
    <div class="group">
      <div class="row has-icon"><span class="ic ic-teal">${I.upload}</span><div class="grow">${HDI18N.h("顯示小雲朵")}<div class="sub">${HDI18N.h("浮在桌面最上層，可以拖到任何位置")}</div></div>${sw('pfOn', d.on, !d.supported)}</div>
      ${d.os === 'windows' ? `<div class="row"><div class="grow">${HDI18N.h("全螢幕時自動隱藏")}<div class="sub">${HDI18N.h("看影片、簡報或玩遊戲時不會擋到")}</div></div>${sw('pfFull', d.fullscreen)}</div>` : ''}
    </div>
    <div class="section-foot">${d.supported ? (""+HDI18N.t("把檔案或資料夾拖到雲朵上，就會複製一份進來。原本的檔案不會動，同名也不會覆蓋。點一下雲朵可以看進度、拿 QR Code 或隱藏。")+"") : (""+HDI18N.t("小雲朵只能在 Mac 和 Windows 的桌面使用")+"")}</div>
    ${d.shares.length ? `
    <div class="section-title">${HDI18N.h("直接放在雲朵上")}</div>
    <div class="group"><label class="row"><div class="grow">${HDI18N.h("預設資料夾")}</div><select id="pfDef" translate="no" style="max-width:60%">${d.shares.map((s) => `<option ${s.name === d.share ? 'selected' : ''}>${esc(s.name)}</option>`).join('')}</select></label></div>
    <div class="section-title">${HDI18N.h("拖過來時冒出的資料夾")}</div>
    <div class="group">${d.shares.map((s, i) => `<label class="row"><div class="grow" translate="no">${esc(s.name)}</div>${sw('pfS' + i, s.shown)}</label>`).join('')}</div>` : ("<div class=\"section-foot\">"+HDI18N.h("請先新增分享資料夾")+"</div>")}`;
  const save = async (b) => { try { await api('POST', '/api/admin/puff', b); } catch (e) { fail(e); renderPuff(); } };
  $('#pfOn').onchange = (e) => save({ on: e.currentTarget.checked });
  if ($('#pfFull')) $('#pfFull').onchange = (e) => save({ fullscreen: e.currentTarget.checked });
  if ($('#pfDef')) $('#pfDef').onchange = (e) => save({ share: e.currentTarget.value });
  d.shares.forEach((_, i) => { $('#pfS' + i).onchange = () => save({ hidden: d.shares.filter((_, k) => !$('#pfS' + k).checked).map((s) => s.name) }); });
}

// ───────── Windows 檔案分享（SMB，445）─────────
async function renderSmb() {
  setNav({ title: (""+HDI18N.t("Windows 檔案分享")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/admin/smb'); } catch (e) { return fail(e); }
  if (!location.hash.startsWith('#/settings/smb')) return;
  if (d.os === 'macos') {
    view().innerHTML = `
      <div class="group">
        <ol class="steps">
          <li>打開「系統設定 → 一般 → 共享」，開啟「檔案共享」</li>
          <li>按旁邊的 ⓘ，加入要分享的資料夾</li>
          <li>按「選項」，在「Windows 檔案共享」勾選你的帳號並輸入密碼</li>
        </ol>
        <button class="row action" id="smbMac">打開系統設定</button>
      </div>
      <div class="section-foot">Mac 要自己勾選帳號，HomeDrop 不能代勞。請不要在路由器轉發 445。</div>`;
    $('#smbMac').onclick = () => api('POST', '/api/admin/smb/settings').catch(fail);
    return;
  }
  if (d.os !== 'windows') { view().innerHTML = '<div class="section-foot">只有 Windows 版可以從這裡開關</div>'; return; }
  const on = d.on.length > 0, unc = (h, n) => `\\\\${h}\\${n}`;
  view().innerHTML = `
    <div class="group">
      <div class="row has-icon"><span class="ic ${on ? 'ic-green' : 'ic-gray'}">${I.folder}</span><div class="grow">${HDI18N.h("Windows 檔案分享（445）")}<div class="sub">${on ? '已開啟' : '關閉中'}</div></div>${sw('smbOn', on)}</div>
    </div>
    <div class="section-foot">${HDI18N.h("開關時 Windows 會跳出系統管理員確認。只開放給同一個網路和 Tailscale，請不要在路由器轉發 445。")}</div>
    ${on ? `
    ${d.running ? '' : '<div class="section-foot" style="color:var(--orange)">Windows 的檔案分享服務沒有在執行，現在連不進來。</div>'}
    <div class="section-title">${HDI18N.h("在檔案總管輸入")}</div>
    ${d.on.map((s) => `<div class="group">${d.hosts.map((h) => `<button class="row" data-copy="${esc(unc(h, s.name))}"><div class="grow"><div class="name" translate="no" style="word-break:break-all;white-space:normal">${esc(unc(h, s.name))}</div><div class="sub">${s.remark === 'HomeDrop:rw' ? '可以改' : '只能看'}</div></div><span class="value">${I.copy.replace('<svg', '<svg width="18" height="18"')}</span></button>`).join('')}</div>`).join('')}
    ${d.account ? `
    <div class="section-title">${HDI18N.h("別台電腦第一次連線")}</div>
    <div class="group">
      <div class="row"><div class="grow">${HDI18N.h("登入帳號")}</div><span class="value" translate="no" style="user-select:all">${esc(d.account)}</span></div>
      ${d.hosts.map((h) => `cmdkey /add:${h} /user:${d.account} /pass`).map((c) => `<button class="row" data-copy="${esc(c)}"><div class="grow"><div class="sub" translate="no" style="font-family:ui-monospace,Menlo,Consolas,monospace;word-break:break-all;white-space:normal">${esc(c)}</div></div><span class="value">${I.copy.replace('<svg', '<svg width="18" height="18"')}</span></button>`).join('')}
    </div>
    <div class="section-foot">${HDI18N.h("在別台電腦的終端機貼上其中一行，輸入密碼後就會記住，之後不用再登入。不要在公用電腦上使用。")}</div>` : ''}
    <div class="section-foot">${HDI18N.h("要改資料夾或權限，請先關閉再重新開啟。在 HomeDrop 移除分享資料夾，不會關掉這裡的分享。")}</div>`
    : `
    <div class="section-title">${HDI18N.h("要分享的資料夾")}</div>
    <div class="group">${d.shares.map((n, i) => `<label class="row"><div class="grow" translate="no">${esc(n)}</div>${sw('smbS' + i, false)}</label>`).join('') || '<div class="row"><div class="grow sub">還沒有可以分享的資料夾</div></div>'}</div>
    <div class="section-title">${HDI18N.h("誰可以用")}</div>
    <div class="group">
      <label class="row"><div class="grow">${HDI18N.h("Windows 帳號")}</div><select id="smbUser" translate="no" style="max-width:60%"><option value="" translate="yes">${HDI18N.h("分享專用帳號（建議）")}</option>${d.users.map((u) => `<option value="${esc(u.sid)}">${esc(u.name)}</option>`).join('')}</select></label>
      <div id="smbNew">
        <label class="row"><div class="grow">${HDI18N.h("設定密碼")}<div class="sub">${HDI18N.h("至少 12 個字，別台電腦連線時要輸入")}</div></div><input id="smbP1" type="password" autocomplete="new-password" maxlength="100" style="width:45%"></label>
        <label class="row"><div class="grow">${HDI18N.h("再輸入一次")}</div><input id="smbP2" type="password" autocomplete="new-password" maxlength="100" style="width:45%"></label>
      </div>
      <div class="row"><div class="grow">${HDI18N.h("可以改檔案")}<div class="sub">${HDI18N.h("關閉時只能看和複製")}</div></div>${sw('smbW', false)}</div>
    </div>`}
    ${on ? '' : ("<div class=\"section-foot\">"+HDI18N.h("分享專用帳號由 HomeDrop 建立，只給你選的資料夾權限；關閉時會停用。HomeDrop 不會儲存密碼。再次開啟時輸入同一組密碼，別台電腦就不用重新登入。")+"</div>")}
    <div class="section-foot">${HDI18N.h("登入要用 Windows 的帳號和密碼，不是 HomeDrop 的帳號，也不能用 PIN。沒有設密碼的帳號連不進來。")}</div>
    <div class="section-foot">${HDI18N.h("從這裡改或刪的檔案，不會進 HomeDrop 垃圾桶，也不會出現在活動紀錄。就算關掉或移除 HomeDrop，分享還是開著，不用時請先在這裡關閉。")}</div>`;
  view().querySelectorAll('[data-copy]').forEach((b) => (b.onclick = () => copyText(b.dataset.copy)));
  if (!on) $('#smbUser').onchange = (e) => { $('#smbNew').hidden = !!e.target.value; };
  $('#smbOn').onchange = async (e) => {
    const c = e.currentTarget, body = { on: c.checked };
    if (body.on) {
      body.shares = d.shares.filter((_, i) => $('#smbS' + i).checked);
      body.write = $('#smbW').checked;
      body.sid = $('#smbUser').value;
      if (!body.shares.length) { c.checked = false; return toast((""+HDI18N.t("請至少選一個資料夾")+"")); }
      if (!body.sid) {
        body.password = $('#smbP1').value;
        const bad = [...body.password].length < 12 ? (""+HDI18N.t("密碼至少要 12 個字")+"") : body.password !== $('#smbP2').value ? (""+HDI18N.t("兩次輸入的密碼不一樣")+"") : '';
        if (bad) { c.checked = false; return toast(bad, true); }
      }
    }
    view().querySelectorAll('input,select').forEach((x) => (x.disabled = true));
    toast((""+HDI18N.t("請在 Windows 跳出的視窗按「是」")+""));
    let r, err;
    try { r = await api('POST', '/api/admin/smb', body); } catch (x) { err = x; }
    if (location.hash.startsWith('#/settings/smb')) await renderSmb();
    if (err) return fail(err);
    if (r.wide) actionSheet('已開啟，但這台電腦的防火牆原本就對所有網路開放 445。請到 Windows 防火牆檢查「檔案及印表機共用」的範圍。', []);
    else toast(body.on ? (""+HDI18N.t("已開啟檔案分享")+"") : (""+HDI18N.t("已關閉檔案分享")+""));
  };
}

async function renderMedia(recheck = false) {
  setNav({ title: (""+HDI18N.t("影音解碼")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  if (!recheck) view().innerHTML = '<div class="spinner"></div>';
  let d;
  try { d = await api('GET', '/api/admin/ffmpeg' + (recheck ? '?recheck=1' : '')); } catch (e) { return fail(e); }
  if (!location.hash.startsWith('#/settings/media')) return;
  const f = d.found, cmd = { macos: 'brew install ffmpeg', windows: 'winget install Gyan.FFmpeg' }[d.os] || 'sudo apt install ffmpeg';
  view().innerHTML = `
    <div class="group">
      <div class="row has-icon"><span class="ic ${f ? 'ic-green' : 'ic-gray'}">${I.play}</span><div class="grow">FFmpeg<div class="sub">${f ? `${HDI18N.h("版本")} <span translate="no">${esc(f.version)}</span>` : (""+HDI18N.t("免費的影音轉檔工具，要自己安裝")+"")}</div></div><span class="value">${f ? (""+HDI18N.t("可用")+"") : (""+HDI18N.t("沒找到")+"")}</span></div>
      ${f ? `<div class="row"><div class="grow sub" translate="no" style="word-break:break-all">${esc(f.path)}</div></div>` : ''}
      <button class="row action" id="ffAgain">${HDI18N.h("重新檢查")}</button>
    </div>
    ${f && !f.hevc ? ("<div class=\"section-foot\" style=\"color:var(--orange)\">"+HDI18N.h("這個版本不能解 HEVC，iPhone 的 HEIC 照片和部分影片可能看不到。請改裝完整版。")+"</div>") : ''}
    <div class="section-foot">${HDI18N.h("有 FFmpeg 時，影片會有縮圖；電腦本身看不了 HEIC 照片時，也會改用它。沒裝也能用，其他功能不受影響。")}</div>
    ${f ? '' : `
    <div class="section-title">${HDI18N.h("怎麼安裝")}</div>
    <div class="group">
      <div class="row"><div class="grow">${d.os === 'windows' ? (""+HDI18N.t("在執行 HomeDrop 的電腦，打開「終端機」貼上這行")+"") : d.os === 'macos' ? (""+HDI18N.t("在執行 HomeDrop 的 Mac，打開「終端機」貼上這行（要先裝 Homebrew）")+"") : (""+HDI18N.t("在執行 HomeDrop 的電腦，打開終端機貼上這行")+"")}<div class="sub" translate="no" style="font-family:ui-monospace,Menlo,Consolas,monospace;user-select:all;margin-top:4px">${cmd}</div></div></div>
      <button class="row action" id="ffCopy">${HDI18N.h("複製指令")}</button>
      ${d.os === 'macos' ? ("<a class=\"row action\" href=\"https://brew.sh\" target=\"_blank\" rel=\"noopener\" style=\"text-decoration:none\">"+HDI18N.h("Homebrew 官方網站")+"</a>") : ''}
      <a class="row action" href="https://ffmpeg.org/download.html" target="_blank" rel="noopener" style="text-decoration:none">${HDI18N.h("FFmpeg 官方網站")}</a>
    </div>
    <div class="section-foot">${HDI18N.h("裝好後回到這頁按「重新檢查」，不用重新開啟 HomeDrop。")}${d.os === 'windows' ? (""+HDI18N.t("自己下載的話，請解壓縮到 C:\\Program Files\\ffmpeg，讓 ffmpeg.exe 在 C:\\Program Files\\ffmpeg\\bin 裡。")+"") : ''}</div>`}`;
  $('#ffAgain').onclick = async (ev) => {
    const b = ev.currentTarget;
    b.disabled = true;
    await renderMedia(true);
    b.disabled = false;
    if ($('#ffAgain') && $('#ffAgain') !== b) toast((""+HDI18N.t("已重新檢查")+""));
  };
  if ($('#ffCopy')) $('#ffCopy').onclick = () => copyText(cmd);
}

// ───────── 使用說明 ─────────
const HELP = [
  ['快速上手', `<ol class="steps">
    <li><b>開啟 HomeDrop</b>：在這台電腦上不用登入，自動是管理員</li>
    <li><b>${HDI18N.h("設定")}</b> → 新增「分享資料夾」，需要的話建立家人的帳號</li>
    <li><b>${HDI18N.h("連線")}</b> → 手機掃 QR Code 就能用；電腦可用 Finder / 檔案總管直接連</li>
  </ol>`],
  ['上傳與下載', `<ul class="steps">
    <li>把檔案或<b>整個資料夾</b>拖進視窗就會上傳；也可以貼上截圖（⌘V / Ctrl+V）</li>
    <li>手機點右上角 ⊕ 選照片、影片或檔案</li>
    <li>斷線不用怕：上傳會<b>自動重試、從中斷處接續</b></li>
    <li>多選後按「下載」，多個檔案或資料夾會打包成一個 ZIP</li>
    <li>單一檔案沒有大小限制（Windows 檔案總管直連除外，見下方）</li>
  </ul>`],
  ['連不上怎麼辦', `<ul class="steps">
    <li>確認手機和電腦連的是<b>同一個 Wi-Fi</b>（訪客網路通常彼此不通）</li>
    <li>電腦的防火牆要允許 HomeDrop（第一次開啟時系統會詢問，請按「允許」）</li>
    <li>電腦的 IP 可能變了：重新掃「連線」頁的 QR Code，或改用「用名稱」</li>
    <li>想讓網址永遠不變：「連線」→「讓網址永遠不變」照著設定路由器</li>
    <li>仍然不行：「設定 → 診斷紀錄」裡的紅色訊息就是原因</li>
  </ul>`],
  ['Finder / 檔案總管直連', `<ul class="steps">
    <li><b>Mac</b>：Finder 按 ⌘K，輸入「連線」頁上的 /dav 網址</li>
    <li><b>Windows</b>：本機 →「連線網路磁碟機」，輸入 /dav 網址</li>
    <li>Windows 用一般連線（http）時，要先匯入「連線」頁的相容性修正檔；開啟安全連線後就不需要</li>
    <li>Windows 檔案總管單檔上限 <b>4 GB</b>（系統限制），更大的檔案請用網頁上傳</li>
  </ul>`],
  ['刪錯了怎麼辦', `<ul class="steps">
    <li>從網頁、Finder、檔案總管刪除的檔案都會先進<b>${HDI18N.h("垃圾桶")}</b></li>
    <li>管理員到「設定 → 垃圾桶」點檔案 →「還原」，會回到原本的位置</li>
    <li>預設 30 天後自動永久刪除，可以調整</li>
  </ul>`],
  ['帳號與權限', `<ul class="steps">
    <li><b>${HDI18N.h("管理員")}</b>：所有功能；<b>${HDI18N.h("可編輯")}</b>：上傳、改名、刪除；<b>${HDI18N.h("唯讀")}</b>：只能瀏覽下載</li>
    <li><b>${HDI18N.h("訪客")}</b>：不用帳號，可設定能不能上傳、哪些資料夾看得到、同時幾台、速度上限</li>
    <li>「設定 → 連線中的裝置」可以看到誰連進來、封鎖可疑的裝置</li>
    <li>「設定 → 活動紀錄」可以查誰在什麼時候上傳、刪除了什麼</li>
  </ul>`],
  ['Google Drive 與外接硬碟', `<ul class="steps">
    <li>從檔案首頁或相簿的其他儲存來源，選擇 Google Drive 或本機掛載。</li>
    <li>Google Drive API 只可讀寫 HomeDrop 已獲授權的檔案。若要瀏覽整個 Google Drive，請掛載 Google Drive 桌面版資料夾。</li>
    <li>內建 OAuth 的 Mac 安裝包可選擇記住登入，授權憑證保存在 macOS 鑰匙圈；中斷並忘記會移除本機記憶。Google 仍可能要求重新登入。</li>
    <li>檔案首頁搜尋後，按「搜尋其他儲存空間」會查詢已掛載硬碟及 Google Drive。Google 搜尋文字只有在你點選時才送給 Google。</li>
    <li>Pro 可設定本機相簿雙重備份。程式結束後任務停止；請確認備份結果，不要把它當成唯一備份。</li>
  </ul>`],
  ['私人空間與照片整理', `<ul class="steps">
    <li>設定 → 新增或編輯分享 → 開啟私人空間，指定家庭帳號。管理員仍可存取；禁止與其他分享重疊。既有公開連結及同步配對將取消。</li>
    <li>相簿 → 照片地圖：從本機原始照片讀取 GPS，顯示位置分布；僅點選 Google 地圖時才傳送該位置。</li>
    <li>歷年今日可找出過去同日的照片；Pro 的重複照片檢查只列出內容完全相同的照片，不會自動刪除。</li>
  </ul>`],
  [(""+HDI18N.t("安全連線（HTTPS）")+""), `<ul class="steps">
    <li>家用網路用一般連線即可；在公司或公共場所建議到「設定」開啟安全連線</li>
    <li>開啟後，每台裝置要<b>先安裝一次信任</b>：掃「連線」頁的設定 QR Code，照畫面操作</li>
    <li>這個憑證只能用在家用網路位址，不能拿來冒充其他網站</li>
  </ul>`],
  ['關閉與開機啟動', `<ul class="steps">
    <li>關掉視窗後 HomeDrop 仍在背景執行，手機照樣能連</li>
    <li>完全結束：選單列 / 系統匣的 HomeDrop 圖示 →「結束 HomeDrop」，或在視窗按 ⌘Q</li>
    <li>「設定 → 開機時自動啟動」打開後，登入電腦就會在背景執行</li>
  </ul>`],
];

function renderHelp() {
  setNav({ title: (""+HDI18N.t("使用說明")+""), back: { label: (""+HDI18N.t("設定")+""), run: () => go('#/settings') } });
  view().innerHTML = HELP.map(([t, body]) => `<div class="section-title">${t}</div><div class="group">${body}</div>`).join('') +
    `<div class="section-foot" style="text-align:center;margin-top:26px">完整說明與下載：<a class="link" href="https://mic1491.github.io/homedrop/" target="_blank" rel="noopener">mic1491.github.io/homedrop</a><br>${about()}</div>`;
}

function renderAccountOnly() {
  view().innerHTML = `
    <div class="section-title">${HDI18N.h("帳號")}</div>
    <div class="group">
      <div class="row has-icon"><span class="ic ic-blue">${I.user}</span><div class="grow">${esc(S.me.signed_in ? S.me.name : (""+HDI18N.t("訪客")+""))}</div><span class="value">${S.me.signed_in ? ROLE_NAMES[S.me.role] : (""+HDI18N.t("未登入")+"")}</span></div>
    </div>
    <div class="group" style="margin-top:22px">
      ${S.me.signed_in ? ("<button class=\"row danger\" id=\"logout\">"+HDI18N.h("登出")+"</button>") : ("<button class=\"row action\" id=\"login\" style=\"justify-content:center\">"+HDI18N.h("登入")+"</button>")}
    </div>
    <div class="section-foot">${S.me.signed_in ? ROLE_DESC[S.me.role] : '訪客只能瀏覽' + (S.me.can_upload ? '和上傳' : '和下載')}。需要更多權限請聯絡管理員。</div>
    <div class="group" style="margin-top:22px"><button class="row has-icon" data-go="#/settings/help"><span class="ic ic-blue">${I.select}</span><div class="grow">${HDI18N.h("使用說明")}</div>${I.chev}</button></div>
    <div class="section-foot" style="margin-top:28px;text-align:center">${about()}</div>`;
  view().querySelectorAll('[data-go]').forEach((b) => (b.onclick = () => go(b.dataset.go)));
  $('#logout') && ($('#logout').onclick = logout);
  $('#login') && ($('#login').onclick = showLogin);
}

async function logout() {
  await api('POST', '/api/logout').catch(() => {});
  await loadMe();
  toast((""+HDI18N.t("已登出")+""));
  if (!S.me.signed_in && !S.me.guest) showLogin(); else route();
}

function roleSeg(cur) {
  return `<div class="segmented" id="role">${Object.entries(ROLE_NAMES).map(([k, l]) => `<button type="button" data-r="${k}" class="${k === cur ? 'on' : ''}">${l}</button>`).join('')}</div><div class="section-foot" id="roleDesc">${ROLE_DESC[cur]}</div>`;
}

function userForm(u) {
  const isNew = !u;
  const sh = formSheet(isNew ? (""+HDI18N.t("新增帳號")+"") : (""+HDI18N.t("編輯帳號")+""), `
    <div class="group" style="margin-top:8px">
      <div class="row"><div style="width:70px">${HDI18N.h("帳號")}</div><input class="left" id="un" value="${esc(u?.name || '')}" ${isNew ? '' : 'disabled'} placeholder="例如：媽媽" autocapitalize="off" autocorrect="off"></div>
      <div class="row"><div style="width:70px">${HDI18N.h("密碼")}</div><input class="left" id="up" type="password" placeholder="${isNew ? '至少 4 個字' : '不修改請留空'}" autocomplete="new-password"></div>
    </div>
    <div class="section-title">${HDI18N.h("權限")}</div>
    ${roleSeg(u?.role || 'editor')}
    ${isNew ? '' : ("<div class=\"group\" style=\"margin-top:28px\"><button class=\"row danger\" id=\"udel\">"+HDI18N.h("刪除帳號")+"</button></div>")}
  `, async (sh) => {
    const role = $('#role .on', sh).dataset.r;
    await api('POST', '/api/admin/user', { name: $('#un', sh).value.trim(), pass: $('#up', sh).value, role });
    toast((""+HDI18N.t("已儲存")+""));
    renderSettings();
  }, isNew ? (""+HDI18N.t("新增")+"") : (""+HDI18N.t("儲存")+""));
  sh.querySelectorAll('#role button').forEach((b) => (b.onclick = () => {
    sh.querySelectorAll('#role button').forEach((x) => x.classList.toggle('on', x === b));
    $('#roleDesc', sh).textContent = ROLE_DESC[b.dataset.r];
  }));
  const d = $('#udel', sh);
  if (d) d.onclick = () => { closeSheet(); setTimeout(() => confirmSheet(`刪除帳號「${u.name}」？`, (""+HDI18N.t("刪除")+""), async () => {
    try { await api('POST', '/api/admin/user/delete', { name: u.name }); toast((""+HDI18N.t("已刪除")+"")); renderSettings(); } catch (e) { fail(e); }
  }), 350); };
}

/** 直接在畫面裡瀏覽這台電腦的資料夾，不用另外跳視窗（跳出的視窗可能被蓋住） */
const PLACE_NAME = { 桌面: (""+HDI18N.t("桌面")+""), 下載: (""+HDI18N.t("下載")+""), 文件: (""+HDI18N.t("文件")+""), 圖片: (""+HDI18N.t("圖片")+""), 影片: (""+HDI18N.t("影片")+""), 音樂: (""+HDI18N.t("音樂")+""), 個人資料夾: (""+HDI18N.t("個人資料夾")+"") };
async function folderBrowser(box, start, done) {
  let seq = 0;
  const go = async (path) => {
    const me = ++seq;
    box.innerHTML = ("<div class=\"row sub\">"+HDI18N.h("讀取中…")+"</div>");
    let r;
    try {
      r = await api('GET', '/api/admin/dirs' + (path ? '?path=' + encodeURIComponent(path) : ''));
    } catch (e) {
      if (me !== seq) return;
      box.innerHTML = `<button class="row action" data-top type="button">‹ ${(""+HDI18N.t("所有位置")+"")}</button><div class="row sub">${esc(e.message || String(e))}</div>`;
      $('[data-top]', box).onclick = () => go('');
      return;
    }
    if (me !== seq) return;
    box.innerHTML = (r.path
      ? `<button class="row action" data-up type="button"><span class="grow">‹ ${r.parent ? (""+HDI18N.t("上一層")+"") : (""+HDI18N.t("所有位置")+"")}</span></button>
         <button class="row action" data-use type="button"><b class="grow">${(""+HDI18N.t("選這個資料夾")+"")}：${esc(r.name || r.path)}</b></button>`
      : '')
      + `<div class="dirs-list">${r.dirs.map((d, i) => `<button class="row has-icon" data-i="${i}" type="button"><span class="ic ic-folder">${I.folder}</span><div class="grow"><div class="name">${esc(r.path ? d.name : PLACE_NAME[d.name] || d.name)}</div></div>${I.chev}</button>`).join('') || ("<div class=\"row sub\">"+HDI18N.h("裡面沒有其他資料夾")+"</div>")}</div>`;
    const up = $('[data-up]', box);
    if (up) up.onclick = () => go(r.parent || '');
    const use = $('[data-use]', box);
    if (use) use.onclick = () => { seq++; done(r.path, r.name); };
    box.querySelectorAll('[data-i]').forEach((b) => (b.onclick = () => go(r.dirs[+b.dataset.i].path)));
  };
  go(start);
}

function shareForm(s, A) {
  const isNew = !s;
  const local = S.me.local;
  const sh = formSheet(isNew ? (""+HDI18N.t("新增分享")+"") : (""+HDI18N.t("編輯分享")+""), `
    <div class="group" style="margin-top:8px">
      <div class="row"><div style="width:70px">${HDI18N.h("名稱")}</div><input class="left" id="sn" value="${esc(s?.name || '')}" placeholder="例如：照片"></div>
      <div class="row"><div style="width:70px">${HDI18N.h("位置")}</div><input class="left" id="sp" value="${esc(s?.path || '')}" placeholder="${S.me.os === 'windows' ? 'D:\\Photos' : '/Users/你/Pictures'}" autocapitalize="off" autocorrect="off" spellcheck="false"></div>
      ${local ? `<button class="row action" id="pick" type="button">${I.folder.replace('<svg', '<svg width="22" height="22"')} ${HDI18N.h("選擇資料夾…")}</button>` : ''}
    </div>
    <div id="dirs" class="group dirs" style="margin-top:12px" hidden></div>
    <div class="group" style="margin-top:22px">
      <div class="row"><div class="grow">訪客看得到<div class="sub">${A.guest.enabled ? '' : '（目前訪客功能已關閉）'}</div></div>${sw('sg', s ? s.guest : true)}</div>
      <div class="row"><div class="grow">${HDI18N.h("私人空間")}<div class="sub">${HDI18N.h("僅管理員與以下指定帳號可存取")}</div></div>${sw('sprivate', !!s?.private)}</div>
      <div id="privateMembers" ${s?.private?'':'hidden'}><div class="section-foot">選擇家庭成員（管理員始終能存取）</div>${A.users.filter(u=>u.role!=='admin').map(u=>`<label class="row"><div class="grow">${esc(u.name)}</div><input type="checkbox" name="shareMember" value="${esc(u.name)}" ${s?.members?.includes(u.name)?'checked':''}></label>`).join('')||'<div class="row sub">請先在設定建立家庭帳號</div>'}<div class="section-foot">私人資料夾不得與其他分享重疊。開啟後會取消該分享既有公開連結及同步配對。</div></div>
    </div>
    ${isNew ? '' : ("<div class=\"group\" style=\"margin-top:28px\"><button class=\"row danger\" id=\"sdel\">"+HDI18N.h("移除分享")+"</button></div><div class=\"section-foot\">"+HDI18N.h("移除分享不會刪除電腦上的檔案。")+"</div>")}
  `, async (sh) => {
    await api('POST', '/api/admin/share', { name: $('#sn', sh).value.trim(), path: $('#sp', sh).value.trim(), guest: $('#sg', sh).checked, private: $('#sprivate',sh).checked, members: [...sh.querySelectorAll('[name=shareMember]:checked')].map(x=>x.value), old_name: s?.name });
    toast((""+HDI18N.t("已儲存")+""));
    renderSettings();
  }, isNew ? (""+HDI18N.t("新增")+"") : (""+HDI18N.t("儲存")+""));
  const syncPrivacy=()=>{const p=$('#sprivate',sh).checked;$('#privateMembers',sh).hidden=!p;$('#sg',sh).disabled=p;if(p)$('#sg',sh).checked=false;};
  $('#sprivate',sh).onchange=syncPrivacy;syncPrivacy();
  const pick = $('#pick', sh);
  if (pick) pick.onclick = () => {
    const box = $('#dirs', sh);
    box.hidden = !box.hidden;
    if (!box.hidden) folderBrowser(box, $('#sp', sh).value.trim(), (path, name) => {
      $('#sp', sh).value = path;
      const n = $('#sn', sh);
      if (!n.value || n.dataset.auto) { n.value = name || path.replace(/[\\/:]+/g, ''); n.dataset.auto = '1'; }
      box.hidden = true;
      toast((""+HDI18N.t("已選好資料夾")+""));
    });
  };
  $('#sn', sh).oninput = (e) => { delete e.target.dataset.auto; };
  const d = $('#sdel', sh);
  if (d) d.onclick = () => { closeSheet(); setTimeout(() => confirmSheet(`移除分享「${s.name}」？檔案不會被刪除`, (""+HDI18N.t("移除")+""), async () => {
    try { await api('POST', '/api/admin/share/delete', { name: s.name }); toast((""+HDI18N.t("已移除")+"")); renderSettings(); } catch (e) { fail(e); }
  }), 350); };
}

// ───────── 啟動 ─────────
(async function boot() {
  try {
    await loadMe();
  } catch {
    view().innerHTML = ("<div class=\"empty\"><b>"+HDI18N.h("無法連線到 HomeDrop")+"</b>"+HDI18N.h("請確認伺服器正在執行")+"</div>");
    return;
  }
  if (!S.me.signed_in && !S.me.guest) return showLogin();
  route();
})();
