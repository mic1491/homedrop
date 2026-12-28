// 把授權檔用密碼加密，給「完全版下載頁」用。密碼只在這台電腦輸入，不會存檔或上傳。
// 用法：node tools/encrypt-license.mjs [授權檔] [輸出檔]
import { webcrypto as c, randomInt } from 'node:crypto';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join } from 'node:path';

const src = process.argv[2] || join(homedir(), 'Documents/HomeDrop 授權金鑰（請備份）/下載頁專用授權碼.txt');
const out = process.argv[3] || 'dist/full-download/data.json';
const ITER = 10_000_000; // 越大越難猜，解鎖也越久（電腦約 3 秒）

function ask(label) {
  if (!process.stdin.isTTY) throw new Error('請直接在終端機執行');
  process.stdout.write(label);
  return new Promise((done) => {
    const inp = process.stdin;
    let s = '';
    inp.setRawMode(true); inp.resume(); inp.setEncoding('utf8');
    const on = (chunk) => {
      for (const ch of chunk) {
        if (ch === '\u0003') { process.stdout.write('\n已取消\n'); process.exit(1); }
        if (ch === '\r' || ch === '\n') {
          inp.setRawMode(false); inp.pause(); inp.off('data', on);
          process.stdout.write('\n');
          return done(s);
        }
        if (ch === '\u007f') s = [...s].slice(0, -1).join('');
        else s += ch;
      }
    };
    inp.on('data', on);
  });
}

const text = readFileSync(src, 'utf8').trim();
if (!text.startsWith('HDPRO-')) throw new Error('這不是 HomeDrop 授權檔');
let pw = process.env.HOMEDROP_TEST_PW; // 不經過提示直接指定（測試用）
let made = false;
if (!pw) {
  console.log('設定完全版下載頁的密碼（至少 20 個字；直接按 Enter 會自動產生一組）');
  for (;;) {
    pw = (await ask('密碼：')).trim();
    if (!pw) {
      const abc = 'abcdefghjkmnpqrstuvwxyz23456789';
      pw = Array.from({ length: 5 }, () => Array.from({ length: 4 }, () => abc[randomInt(abc.length)]).join('')).join('-');
      made = true;
      break;
    }
    if ([...pw].length < 20) { console.log('太短了，檔案是公開的，別人可以慢慢猜。請用 20 個字以上。'); continue; }
    if ((await ask('再輸入一次：')).trim() !== pw) { console.log('兩次不一樣，請重來。'); continue; }
    break;
  }
}
const salt = c.getRandomValues(new Uint8Array(16));
const iv = c.getRandomValues(new Uint8Array(12));
const base = await c.subtle.importKey('raw', new TextEncoder().encode(pw.normalize('NFKC')), 'PBKDF2', false, ['deriveKey']);
const key = await c.subtle.deriveKey({ name: 'PBKDF2', hash: 'SHA-256', salt, iterations: ITER }, base, { name: 'AES-GCM', length: 256 }, false, ['encrypt']);
const data = await c.subtle.encrypt({ name: 'AES-GCM', iv }, key, new TextEncoder().encode(text));
const b = (x) => Buffer.from(x).toString('base64');
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, JSON.stringify({ iter: ITER, salt: b(salt), iv: b(iv), data: b(data) }) + '\n');
if (made) console.log(`\n你的密碼（只顯示這一次，請存到密碼管理器）：\n\n    ${pw}\n`);
console.log(`完成：${out}`);
