// The Italian of what the page shows from its data (the Lab, the engine tests, the start script's choices and helps),
// with the page's own tr(). No page and no engine needed:
//   cd launcher; node --test tests/words.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = f => readFileSync(new URL('../src/ui/' + f, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const page = read('index.html'), IT = JSON.parse(read('lang-it.json'));
const from = page.indexOf('const IT_PATTERNS ='), to = page.indexOf('// LauncherLanguage: auto follows');
assert.ok(from > 0 && to > from, 'tr() is not where this test looks for it in index.html');
const tr = new Function('IT', page.slice(from, to) + "\nLANG = 'it'; return tr;")(IT);

// The same in both languages: names, numbers with their unit, and words Italian players use as they are.
const SAME = /^\d+x\d+ \(\d+:\d+ ultrawide\)$|^[\d.,x:+\-\u2013 /%°]*(fps|MB|GB|MiB|GiB|KB|ms|m|s|px|Hz|MHz|threads?|x)?$|^(Mouse|Controller|HDR|SDR|FSR( [\d.]+)?|DLSS|DLAA|XeSS|TAA|VRR|MVFG|Lab|Mod|Series [SX]|NVIDIA|AMD|Intel|Tessellation|Tearing|Bloom|Anti-Lag( 2)?|Reflex|Log|Default|Release|Variable-rate shading|English|Italiano|Deutsch|Español|Français|Polski|Português.*|Русский|日本語|한국어|简体中文|繁體中文)$/;
const italian = t => SAME.test(t) || tr(t) !== t;
const lost = list => [...new Set(list.filter(([, t]) => typeof t === 'string' && /[A-Za-z]{2}/.test(t) && !italian(t)).map(([w, t]) => `${w}: ${t}`))];

test('every pattern can be read, and names only groups it has', () => {
  for (const [pattern, words, own] of IT.patterns) {
    const groups = new RegExp(pattern + '|').exec('').length - 1;
    for (const [, n] of words.matchAll(/\$(\d)/g)) assert.ok(Number(n) <= groups, `${pattern}: no group ${n}`);
    for (const n of own || []) assert.ok(n <= groups && words.includes('$' + n), `${pattern}: group ${n} is not in its Italian`);
  }
});

test('the Lab and the engine tests have their Italian', () => {
  const all = [];
  for (const file of ['lab.json', 'engine-tests.json']) for (const x of JSON.parse(read(file))) {
    for (const k of ['label', 'about', 'group', 'look', 'cost', 'tried', 'release', 'fixed']) all.push([`${file} ${x.key} ${k}`, x[k]]);
    for (const l of x.labels || []) all.push([`${file} ${x.key} value`, l]);
  }
  for (const [k, t] of Object.entries(JSON.parse(read('lab-tried.json')))) all.push(['lab-tried.json ' + k, t]);
  assert.ok(all.length > 500);
  assert.deepEqual(lost(all), []);
});

test("the start script's choices and helps have their Italian", () => {
  const spec = JSON.parse(read('spec.json')), all = [];
  // (The button icons are named after their controllers: names.)
  for (const [k, l] of Object.entries(spec.options)) if (k !== 'Prompts') for (const [, label] of l) all.push(['option ' + k, label]);
  assert.ok(all.length > 100);
  assert.deepEqual(lost(all), []);
  assert.deepEqual(Object.keys(spec.help).filter(k => !Object.hasOwn(IT.notes, k)), []);
});

test('a text made of others comes out whole', () => {
  for (const [en, it] of [
    ['Your saves are on E:, which is not connected. Nothing started.', 'I tuoi salvataggi sono su E:, che non è collegato. Non è partito niente.'],
    ['Your copy: Not a 64-bit program: not the game. Nothing started.', 'La tua copia: Non è un programma a 64 bit: non è il gioco. Non è partito niente.'],
  ]) assert.equal(tr(en), it);
  // Half Italian and half English is worse than English: a text with a part nobody translated stays as it is.
  assert.equal(tr('Not ready. Zzyzx was never translated.'), 'Not ready. Zzyzx was never translated.');
});
