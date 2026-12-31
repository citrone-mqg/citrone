// The launcher's colours: :root in src/ui/index.html holds the names and values of the engine's own
// palette (crates/hle-core/src/palette.rs), no other colour is written anywhere in src/ui, and every
// text can be read on every ground it is laid on. No page and no engine needed:
//   cd launcher; node --test tests/palette.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';

const ui = new URL('../src/ui/', import.meta.url);
const read = name => readFileSync(new URL(name, ui), 'utf8').replace(/\r\n/g, '\n');
const page = read('index.html');
const rust = readFileSync(new URL('../../crates/hle-core/src/palette.rs', import.meta.url), 'utf8');
const rootAt = page.indexOf(':root{'), rootEnd = page.indexOf('\n}', rootAt);
assert.ok(rootAt > 0 && rootEnd > rootAt, 'the page has its :root block');
const root = page.slice(rootAt, rootEnd).replace(/\/\*[^]*?\*\//g, '');
const vars = Object.fromEntries([...root.matchAll(/--([\w-]+):([^;]+);/g)].map(m => [m[1], m[2].trim()]));

// What a value of :root comes to, as [r, g, b]: a literal, another name, or two names mixed.
function rgb(value) {
  let m;
  if ((m = /^#([0-9a-f]{6})$/i.exec(value))) return [0, 2, 4].map(i => parseInt(m[1].slice(i, i + 2), 16));
  if ((m = /^var\(--([\w-]+)\)$/.exec(value))) { assert.ok(vars[m[1]], `--${m[1]} is in :root`); return rgb(vars[m[1]]); }
  if ((m = /^color-mix\(in srgb,(var\(--[\w-]+\)) (\d+)%,(var\(--[\w-]+\))\)$/.exec(value))) {
    const a = rgb(m[1]), b = rgb(m[3]), p = m[2] / 100;
    return a.map((v, i) => v * p + b[i] * (1 - p));
  }
  throw new Error('not a colour: ' + value);
}
const light = c => { const [r, g, b] = c.map(v => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
const ratio = (a, b) => { const x = light(rgb(a)), y = light(rgb(b)); return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05); };
const of = name => `var(--${name})`;

test("the page's colours are the engine's, by name and by value", () => {
  const triple = '\\[0x(\\w\\w), 0x(\\w\\w), 0x(\\w\\w)\\]';
  const want = {};
  for (const m of rust.matchAll(new RegExp(`pub const (\\w+): Rgb = ${triple}`, 'g'))) want[m[1].toLowerCase().replace(/_/g, '-')] = `#${m[2]}${m[3]}${m[4]}`.toUpperCase();
  const kinds = /pub const KINDS: \[Rgb; \d+\] = \[([^;]+)\];/.exec(rust);
  [...kinds[1].matchAll(new RegExp(triple, 'g'))].forEach((m, i) => { want['kind-' + (i + 1)] = `#${m[1]}${m[2]}${m[3]}`.toUpperCase(); });
  assert.ok(Object.keys(want).length >= 20, 'palette.rs was read');
  const have = Object.fromEntries(Object.entries(vars).filter(([, v]) => v.startsWith('#')).map(([k, v]) => [k, v.toUpperCase()]));
  assert.deepEqual(have, want);
});

test('no colour is written outside :root', () => {
  const found = [];
  for (const name of readdirSync(ui).filter(n => /\.(html|css|js)$/.test(n))) {
    let text = read(name);
    if (name === 'index.html') text = text.slice(0, rootAt) + root.replace(/[^\n]/g, ' ') + text.slice(rootEnd);
    // Addresses inside a picture (url(#a), href="#b") and characters (&#8217;) are not colours.
    text = text.replace(/\/\*[^]*?\*\//g, s => s.replace(/[^\n]/g, ' ')).replace(/(url\(|href="|&)#[\w-]+/g, ' ');
    text.split('\n').forEach((line, i) => {
      if (/^\s*\/\//.test(line)) return;
      const bad = /#[0-9a-f]{3,8}\b(?![\w-])|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(\s*[\d.]|(?:color|background|fill|stroke|border[\w-]*|outline|box-shadow)\s*[:=]\s*["']?[^;"'}]*\b(?:black|white|red|green|blue|yellow|orange|gr[ae]y|silver|gold|purple|violet)\b(?![\w-]*\))/i.exec(line);
      if (bad && !/^#\d+$/.test(bad[0])) found.push(`${name}:${i + 1}: ${bad[0].slice(0, 60)}`);
    });
  }
  assert.deepEqual(found, []);
});

test('every name used is in :root or set by the page', () => {
  const all = readdirSync(ui).filter(n => /\.(html|css|js)$/.test(n)).map(read).join('\n');
  const made = new Set([...all.matchAll(/--([a-z][\w-]*)\s*(?:['"],|:)/g)].map(m => m[1]));
  const missing = [...new Set([...all.matchAll(/var\(--([a-z][\w-]*)\)/g)].map(m => m[1]))].filter(n => !made.has(n));
  assert.deepEqual(missing, []);
});

test('every text can be read on every ground (4.5 to 1)', () => {
  const grounds = ['ground', 'deep', 'card', 'raised'], bad = [];
  const pair = (t, g) => { const r = ratio(of(t), of(g)); if (r < 4.5) bad.push(`--${t} on --${g}: ${r.toFixed(2)}`); };
  for (const t of ['text', 'soft', 'mute', 'accent', 'accent-lit', 'zest', 'ok', 'warn', 'bad', 'ice', 'violet', 'mint']) for (const g of grounds) pair(t, g);
  for (const t of ['text', 'soft', 'mute']) for (const g of ['ok-tint', 'warn-tint', 'bad-tint', 'accent-tint', 'line']) pair(t, g);
  for (const k of ['ok', 'warn', 'bad', 'accent']) { pair(k, k + '-tint'); pair('on-accent', k); }
  for (const g of ['accent-lit', 'zest', 'ice', 'violet', 'mint']) pair('on-accent', g);
  assert.deepEqual(bad, []);
  // What can be pressed or filled in keeps an edge that is seen (3 to 1).
  for (const g of grounds) assert.ok(ratio(of('edge'), of(g)) >= 3, `--edge on --${g}: ${ratio(of('edge'), of(g)).toFixed(2)}`);
});

test('a rule that sets both its text and its ground can be read', () => {
  const css = page.slice(page.indexOf('<style'), page.indexOf('</style')) + (readdirSync(ui).includes('citrone.css') ? read('citrone.css') : '');
  const bad = [];
  for (const m of css.replace(/\/\*[^]*?\*\//g, '').matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const t = /(?:^|;)\s*color:var\(--([\w-]+)\)/.exec(m[2]), g = /(?:^|;)\s*background(?:-color)?:var\(--([\w-]+)\)/.exec(m[2]);
    if (!t || !g || g[1] === 'shade') continue;
    const r = ratio(of(t[1]), of(g[1]));
    if (r < 4.5) bad.push(`${m[1].trim()}: --${t[1]} on --${g[1]} ${r.toFixed(2)}`);
  }
  assert.deepEqual(bad, []);
});
