const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const source = fs.readFileSync('web/app.js', 'utf8');
const fn = source.slice(source.indexOf('const ZIP_SHARE_LIMIT'), source.indexOf('async function download(parts)'));
function fixture({ mobile = true, oversize = false, error = false } = {}) {
  const c = { sheets: [], shares: [], downloads: [], failures: [], cancelled: false };
  const context = {
    File, Uint8Array, decodeURIComponent,
    canShareFiles: () => mobile,
    api: async (method, url, body) => {
      assert.equal(method, 'POST'); assert.equal(url, '/api/zip');
      assert.equal(body.path, '/share'); assert.equal(body.names[0], 'folder');
      return { url: '/api/zip/token/folder.zip' };
    },
    vpath: p => '/' + p.join('/'), toast: () => {},
    I: { shareOut: '', download: '' },
    document: { createElement: () => ({ click() { c.downloads.push(this.href); }, remove() {} }), body: { appendChild() {} } },
    actionSheet: (title, actions) => c.sheets.push(actions),
    navigator: { canShare: ({ files }) => files[0].name === 'folder.zip', share: async data => c.shares.push(data) },
    fail: e => c.failures.push(e),
    fetch: async () => {
      let read = false;
      return { ok: !error, body: { getReader: () => ({
        read: async () => read ? { done: true } : (read = true, { done: false, value: new Uint8Array(oversize ? 25 * 1024 * 1024 : 100) }),
        cancel: async () => { c.cancelled = true; }, releaseLock() {}
      }) } };
    }
  };
  c.run = () => vm.runInNewContext(fn + "\nzipShare(['share'], ['folder'])", context);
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
