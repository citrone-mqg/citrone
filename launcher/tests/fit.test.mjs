// Whether an engine test of the Lab fits this PC, and what the launcher says where it does not
// (src/ui/index.html, between FIT-PURE-BEGIN and FIT-PURE-END, and src/ui/engine-tests.json). No page
// and no engine needed:
//   cd launcher; node --test tests/fit.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const page = readFileSync(new URL('../src/ui/index.html', import.meta.url), 'utf8');
const begin = page.indexOf('// FIT-PURE-BEGIN');
const end = page.indexOf('// FIT-PURE-END');
assert.ok(begin > 0 && end > begin, 'the page has its FIT-PURE block');
const { FIT_THEN, fitCheck, fitWords, fitBeside, fitOf, fitNeeds } = new Function(page.slice(begin, end) + '\nreturn { FIT_THEN, fitCheck, fitWords, fitBeside, fitOf, fitNeeds };')();
const tests = JSON.parse(readFileSync(new URL('../src/ui/engine-tests.json', import.meta.url), 'utf8'));
const entry = key => tests.find(e => e.key === key);

const cpu = (name, l3, threads) => ({ name, l3, threads });
const pc = (cardName, vendor, family, cardMB, processor, ramMB) => ({ cardName, vendor, family, cardMB, rt: true, cpu: processor, ramMB });
const R5900X = cpu('AMD Ryzen 9 5900X 12-Core Processor', [[32, 12], [32, 12]], 24);
// The PC the tests were tried on; the RTX 3060 one; and others by what each entry asks.
const HERE = pc('AMD Radeon RX 7900 XTX', 0x1002, 'RDNA 3', 24560, R5900X, 32680);
const RTX = pc('NVIDIA GeForce RTX 3060', 0x10de, 'RTX 30', 12110, cpu('AMD Ryzen 5 5600X 6-Core Processor', [[32, 12]], 12), 16310);
const RX68 = pc('AMD Radeon RX 6800', 0x1002, 'RDNA 2', 16370, cpu('AMD Ryzen 9 9950X 16-Core Processor', [[32, 16], [32, 16]], 32), 65200);
const X3D = Object.assign({}, HERE, { cpu: cpu('AMD Ryzen 9 7950X3D 16-Core Processor', [[96, 16], [32, 16]], 32) });

test('every need is a word the page knows, and says what happens without it', () => {
  for (const e of tests) {
    for (const [list, then] of [['needs', 'unfit'], ['triedOn', 'risk']]) {
      if (!e[list]) { assert.equal(e[then], undefined, `${e.key}: ${then} without ${list}`); continue; }
      assert.ok(FIT_THEN[e[then]], `${e.key}: ${then} is ${e[then]}`);
      for (const word of e[list]) {
        const at = word.indexOf('=');
        if (at >= 0) assert.ok(e.values.includes(word.slice(0, at)), `${e.key}: ${word} names none of its values`);
        const c = fitCheck(at < 0 ? word : word.slice(at + 1), HERE);
        assert.ok(c && c.known && c.need.length === 2 && c.have.length === 2 && ![...c.need, ...c.have].some(t => /undefined|NaN|null/.test(t)), `${e.key}: ${word}`);
      }
    }
    // The other tests it does nothing without are tests of the list, at values they take.
    for (const w of e.with || []) {
      const [k, v] = w.split('=');
      assert.ok(entry(k) && k !== e.key && (v === undefined || entry(k).values.includes(v)), `${e.key}: with ${w}`);
    }
  }
});

test('a test that does nothing without another one says which', () => {
  const on = set => k => set[k] || '';
  assert.deepEqual(fitBeside(entry('HLE_LIST_BOOST'), on({})), [['HLE_LIST_PRIORITY', 'above']]);
  assert.deepEqual(fitBeside(entry('HLE_LIST_BOOST'), on({ HLE_LIST_PRIORITY: '0' })), [['HLE_LIST_PRIORITY', 'above']]);
  assert.deepEqual(fitBeside(entry('HLE_LIST_BOOST'), on({ HLE_LIST_PRIORITY: 'above' })), []);
  assert.deepEqual(fitBeside(entry('HLE_LEVER_CYCLE'), on({})), [['HLE_FAST_EVENT_US', '']]);
  assert.deepEqual(fitBeside(entry('HLE_LEVER_CYCLE'), on({ HLE_FAST_EVENT_US: '100' })), []);
  assert.deepEqual(fitBeside(entry('HLE_CORES'), on({})), []);
});

test('on the PC they were tried on, everything fits', () => {
  for (const e of tests) for (const v of ['', ...e.values]) {
    const f = fitOf(e, v, HERE);
    assert.ok(['any', 'ok'].includes(f.state) && !f.say && !f.harm, `${e.key}=${v}: ${f.state}`);
  }
  assert.equal(fitOf(entry('HLE_CORES'), 'split', HERE).state, 'ok');
  assert.equal(fitOf(entry('HLE_PAD_FRESH'), '1', HERE).state, 'any');
});

test('an NVIDIA card, one block of processor, 16 GB', () => {
  const lean = fitOf(entry('HLE_LEAN_SHADERS'), '1', RTX);
  assert.deepEqual([lean.state, lean.harm], ['no', false]);
  assert.match(lean.say[0], /needs an AMD graphics card; this PC has NVIDIA GeForce RTX 3060\. Turned on, neither the picture nor the frame rate changes here/);
  assert.match(lean.say[1], /serve una scheda video AMD; questo PC ha NVIDIA GeForce RTX 3060\. Accesa, qui non cambiano né l'immagine né gli fps/);
  const cores = fitOf(entry('HLE_CORES'), 'split', RTX);
  assert.deepEqual([cores.state, cores.harm], ['no', false]);
  assert.match(cores.say[0], /this PC has AMD Ryzen 5 5600X 6-Core Processor \(cache: 32 MB over 12 threads\)\. Turned on, the game runs as with Fastest cores/);
  // Large submissions go in two groups on an NVIDIA card whatever this says.
  assert.match(fitOf(entry('HLE_SPLIT_SENDS'), '1', RTX).say[1], /Con questa scheda è già accesa da sola/);
  // The light rays run on any card, tried on one family: harm is possible, and said.
  const rays = fitOf(entry('HLE_PROBE_RAYS'), '1', RTX);
  assert.deepEqual([rays.state, rays.harm], ['untried', true]);
  assert.match(rays.say[0], /so far only with a Radeon RX 7000 card \(RDNA 3\).*graphics card can stop answering/);
  // 1 GB of sounds asks for 32 GB of RAM; 128 MB for nothing.
  assert.equal(fitOf(entry('HLE_SOUND_STORE'), '128', RTX).state, 'any');
  const sounds = fitOf(entry('HLE_SOUND_STORE'), '1024', RTX);
  assert.deepEqual([sounds.state, sounds.harm], ['no', true]);
  assert.match(sounds.say[1], /almeno 32 GB di RAM; questo PC ha 16 GB\. Accesa, la memoria può finire/);
});

test('another AMD card, other processors', () => {
  const lean = fitOf(entry('HLE_LEAN_SHADERS'), '1', RX68);
  assert.deepEqual([lean.state, lean.harm], ['untried', true]);
  // Two equal halves, but never tried on that one: slower at worst.
  const cores = fitOf(entry('HLE_CORES'), 'split', RX68);
  assert.deepEqual([cores.state, cores.harm], ['untried', true]);
  assert.match(cores.say[0], /so far only with a Ryzen 9 5900X; this PC has AMD Ryzen 9 9950X.*It breaks nothing/);
  // A Ryzen 9 5900XT has sixteen cores and is not the 5900X, though its name begins the same.
  const r5900xt = Object.assign({}, HERE, { cpu: cpu('AMD Ryzen 9 5900XT 16-Core Processor', [[32, 16], [32, 16]], 32) });
  assert.match(fitOf(entry('HLE_CORES'), 'split', r5900xt).say[0], /so far only with a Ryzen 9 5900X; this PC has AMD Ryzen 9 5900XT/);
  // Two caches of different size are no halves; nor are six cores a side with one thread each.
  assert.equal(fitOf(entry('HLE_CORES'), 'split', X3D).state, 'no');
  assert.equal(fitOf(entry('HLE_CORES'), 'split', Object.assign({}, HERE, { cpu: cpu(R5900X.name, [[32, 6], [32, 6]], 12) })).state, 'no');
});

test('what was measured on one PC only says so on any other, and what can go wrong there', () => {
  const one = ['HEAP_HOLD_ONCE', 'LEAN_LISTS', 'STREAM_REUSE', 'TABLE_ONE_READ', 'TABLE_WORDS_AT_BIND', 'HOT_TABLES', 'READS_PAST_CACHE', 'PRESENT_GATE_WAIT_MS',
    'OBJECTS_EARLY', 'AHEAD_TOGETHER', 'HEAP_PASS_SPREAD', 'HEAP_PASS_THREADS', 'STREAM_ASIDE', 'SORT_DRAWS', 'FINE_SLICES', 'MIPS_LOCK_BRIEF', 'DEFER_LISTS'];
  for (const k of one) {
    const e = entry('HLE_' + k), f = fitOf(e, e.values[0], RTX);
    assert.deepEqual([f.state, f.harm], ['untried', true], k);
    assert.match(f.say[0], /so far only with a Ryzen 9 5900X; this PC has AMD Ryzen 5 5600X/, k);
    assert.ok(!/any (PC|processor|graphics card)|not (measured|tried) in play yet/i.test(e.about + e.cost), k);
  }
  // The same processor with an older card, and a card under 14 GB, where the game takes the smaller console's settings.
  const older = Object.assign({}, HERE, { cardName: 'AMD Radeon RX 6900 XT', family: 'RDNA 2', cardMB: 16370 });
  assert.match(fitOf(entry('HLE_HOT_TABLES'), '1', older).say[0], /so far only with a Radeon RX 7000 card \(RDNA 3\).*can come out wrong or flicker/);
  const small = Object.assign({}, HERE, { cardName: 'AMD Radeon RX 7700 XT', cardMB: 12280 });
  for (const k of ['HLE_HEAP_HOLD_ONCE', 'HLE_LEAN_SHADERS', 'HLE_FRAME_POOL']) assert.match(fitOf(entry(k), entry(k).values[0], small).say[1], /almeno 14 GB di memoria; questo PC ha 12 GB/, k);
  // Tried on an RX 7900 XTX alone, and what can go wrong is the card itself: of its family only it has 24 GB.
  const xt = pc('AMD Radeon RX 7900 XT', 0x1002, 'RDNA 3', 20464, R5900X, 32680);
  for (const k of ['HLE_NATIVE_FORMS', 'HLE_HELPER_WAVES']) {
    assert.equal(fitOf(entry(k), entry(k).values[0], HERE).state, 'ok', k);
    const f = fitOf(entry(k), entry(k).values[0], xt);
    assert.deepEqual([f.state, f.harm], ['untried', true], k);
    assert.match(f.say[1], /almeno 24 GB di memoria; questo PC ha 20 GB/, k);
  }
});

test('the ray tracing memory in one piece was tried on an AMD card alone', () => {
  const big = pc('NVIDIA GeForce RTX 4090', 0x10de, 'RTX 40', 24564, R5900X, 32680);
  const f = fitOf(entry('HLE_RT_WHOLE'), '1', big);
  assert.deepEqual([f.state, f.harm], ['untried', true]);
  assert.match(f.say[0], /so far only with a Radeon RX 7000 card \(RDNA 3\); this PC has NVIDIA GeForce RTX 4090/);
});

test('the advice for a strong PC turns on no test that hung a card or gains nothing', () => {
  const advice = new Function(page.slice(page.indexOf('const LAB_ADVICE = {'), page.indexOf('const LAB_PC = {')) + '\nreturn LAB_ADVICE;')();
  for (const side of [advice.high, advice.low]) for (const a of side.filter(x => x.part === 'engine')) assert.ok(entry(a.key) && (a.value === '' || entry(a.key).values.includes(a.value)), a.key);
  assert.deepEqual(advice.high.filter(a => a.part === 'engine' && a.value), []);
});

test('what cannot be told is not said', () => {
  assert.equal(fitOf(entry('HLE_CORES'), 'split', null).state, '');
  assert.equal(fitOf(entry('HLE_CORES'), 'split', { vendor: 0x1002, cpu: { name: '', l3: [] } }).state, '');
  assert.equal(fitOf(entry('HLE_LEAN_SHADERS'), '1', { vendor: 0 }).state, '');
  assert.equal(fitCheck('no such word', HERE), null);
});

test('a need of one value counts for that value, and of a number for those above it', () => {
  assert.deepEqual(fitWords(['1024=ram:32', 'amd'], '1024'), ['ram:32', 'amd']);
  assert.deepEqual(fitWords(['1024=ram:32', 'amd'], '128'), ['amd']);
  assert.deepEqual(fitWords(undefined, '1'), []);
  // A number typed in the extra settings above it counts too; under it, or no number, does not.
  assert.deepEqual(fitWords(['1024=ram:32'], '2048'), ['ram:32']);
  assert.deepEqual(fitWords(['1024=ram:32'], '512'), []);
  assert.deepEqual(fitWords(['split=halves'], 'fast'), []);
});

test('what each needs, in words', () => {
  assert.deepEqual(fitNeeds(entry('HLE_PAD_FRESH')), ['any PC.', 'qualsiasi PC.']);
  assert.deepEqual(fitNeeds(entry('HLE_SOUND_STORE')), ['1 GB: 32 GB of RAM or more.', '1 GB: almeno 32 GB di RAM.']);
  assert.deepEqual(fitNeeds(entry('HLE_LEAN_SHADERS')), ['an AMD graphics card; tried so far only with a Radeon RX 7000 card (RDNA 3), a graphics card with 14 GB of memory or more.',
    'una scheda video AMD; provata finora solo con una scheda Radeon RX 7000 (RDNA 3), una scheda video con almeno 14 GB di memoria.']);
});
