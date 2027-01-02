const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('web/app.js', 'utf8');
const fn = source.slice(source.indexOf('const ZIP_SHARE_LIMIT'), source.indexOf('/** 本機打包'));
function fixture({ mobile = true, oversize = false, error = false, fixed = 100, secure = true, me = {}, drive = false, entries } = {}) {
  const c = { sheets: [], shares: [], downloads: [], failures: [], sent: [], titles: [], fetched: 0, cancelled: false };
  const context = {
    File, Uint8Array, decodeURIComponent,
    canShareFiles: () => mobile && secure, isMobile: () => mobile, window: { isSecureContext: secure },
    S: { me }, fmtSize: (n) => n + ' B', ext: (n) => n.split('.').pop(), isMediaName: (n) => /\.(jpg|mp4)$/.test(n),
    fileUrl: (p) => '/f/' + p.join('/'), sendZip: (url, to) => c.sent.push([url, to]), go: () => {},
    api: async (method, url, body) => {
      if (url === '/api/admin/cloud') return { connected: drive };
      if (url === '/api/info') return { https: false };
      assert.equal(method, 'POST'); assert.equal(url, '/api/zip');
      assert.equal(body.path, '/share'); assert.equal(body.names[0], entries ? entries[0].name : 'folder'); assert.equal(body.measure, true);
      return { url: '/api/zip/token/folder.zip', files: 2, size: fixed, fixed };
    },
    vpath: p => '/' + p.join('/'), toast: () => {},
    I: {},
    document: { createElement: () => ({ click() { c.downloads.push(this.href); }, remove() {} }), body: { appendChild() {} } },
    actionSheet: (title, actions) => { c.titles.push(title); c.sheets.push(actions); },
    navigator: { canShare: ({ files }) => files.length > 0, share: async data => c.shares.push(data) },
    fail: e => c.failures.push(e),
    fetch: async () => {
      c.fetched++;
      let read = false;
      return { ok: !error, body: { getReader: () => ({
        read: async () => read ? { done: true } : (read = true, { done: false, value: new Uint8Array(oversize ? 25 * 1024 * 1024 : 100) }),
        cancel: async () => { c.cancelled = true; }, releaseLock() {}
      }) } };
    }
  };
  c.run = () => (context.entries = entries, context.names = entries ? entries.map((e) => e.name) : ['folder'], vm.runInNewContext(fn + "\nzipShare(['share'], names, entries)", context));
  return c;
}
test('mobile: preparing does not share until explicit click', async () => {
  const c = fixture(); await c.run();
  assert.equal(c.shares.length, 0); assert.equal(c.sheets.length, 1);
  await c.sheets[0][0].run();
  assert.equal(c.shares[0].files[0].size, 100);
});
test('desktop: offers download without attempting native share', async () => {
  const c = fixture({mobile:false}); await c.run();
  c.sheets[0][0].run();
  assert.equal(c.downloads[0], '/api/zip/token/folder.zip');
});
test('oversized ZIP: cancels buffer and offers streaming download', async () => {
  const c = fixture({oversize:true}); await c.run();
  assert.equal(c.cancelled, true); assert.equal(c.shares.length, 0);
  assert.equal(c.sheets[0].length, 1);
});
test('failed response: reports error and does not share', async () => {
  const c = fixture({error:true}); await c.run();
  assert.equal(c.failures.length, 1); assert.equal(c.sheets.length, 0);
});

test('known too large: warns before fetching anything', async () => {
  const c = fixture({fixed: 30 * 1024 * 1024}); await c.run();
  assert.equal(c.fetched, 0); assert.match(c.titles[0], /24 MB/); assert.equal(c.sheets[0].length, 1);
});
test('host computer: save to Downloads; Drive only when connected', async () => {
  const me = { local: true, admin: true, os: 'macos' };
  const a = fixture({mobile:false, me}); await a.run();
  assert.equal(a.sheets[0].length, 1); a.sheets[0][0].run();
  assert.deepEqual(a.sent, [['/api/zip/token/folder.zip', 'save']]);
  const b = fixture({mobile:false, me, drive:true}); await b.run();
  b.sheets[0][1].run(); assert.equal(b.sent[0][1], 'drive');
});
test('phone over plain HTTP: offers download and explains why', async () => {
  const c = fixture({secure:false}); await c.run();
  assert.equal(c.fetched, 0); assert.equal(c.sheets[0].length, 2);
  await c.sheets[0][1].run(); assert.match(c.titles[1], /HTTPS/);
});
test('photos on phone: shared directly without a ZIP, after a second tap', async () => {
  const entries = [{ name: 'a.jpg', size: 100 }, { name: 'b.mp4', size: 100 }];
  const c = fixture({entries}); await c.run();
  await c.sheets[0][0].run(); assert.equal(c.shares.length, 0);
  await c.sheets[1][0].run();
  assert.equal(c.shares[0].files.map((f) => f.type).join(), 'image/jpeg,video/mp4');
  const d = fixture({entries: [...entries, { name: 'x.txt', size: 1 }]}); await d.run();
  assert.match(d.titles[0], /ZIP/);
});
