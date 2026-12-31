// What the player changed in the game, taken for the launcher's own choices (src/ui/taken.js, between
// TAKEN-PURE-BEGIN and TAKEN-PURE-END), with the launcher's own list of choices. No page and no engine needed:
//   cd launcher; node --test tests/taken.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = f => readFileSync(new URL(f, import.meta.url), 'utf8');
const code = read('../src/ui/taken.js');
const { TAKEN_ROWS, takenValue, takenRead, takenIn, takenBack, takenStands } = new Function(code.slice(code.indexOf('// TAKEN-PURE-BEGIN'), code.indexOf('// TAKEN-PURE-END')) +
  '\nreturn { TAKEN_ROWS, takenValue, takenRead, takenIn, takenBack, takenStands };')();
const SPEC = JSON.parse(read('../src/ui/spec.json'));
const TESTS = JSON.parse(read('../src/ui/engine-tests.json'));
const engine = read('../../crates/hle-game/src/settings.rs'), extra = read('../../crates/hle-system/src/settings/extra.rs');
const start = more => Object.assign(Object.fromEntries([...Object.entries(SPEC.options).map(([k, v]) => [k, v[0][0]]), ...SPEC.texts.map(k => [k, ''])]), more);
const change = (key, value, name) => ({ key, name: name || TAKEN_ROWS[key][2], value });
const taken = (s, list, pc, here) => takenIn(SPEC, TESTS, start(s), list, pc, here);
const RTX = { rtx: true, dlss: true };

test('every row names a choice of the launcher, and every value said another way is one of its own', () => {
  for (const [key, [k, map]] of Object.entries(TAKEN_ROWS)) {
    assert.ok(SPEC.options[k], `${key}: ${k}`);
    for (const v of Object.values(map)) assert.ok(SPEC.options[k].some(o => o[0] === v), `${key}: ${v} is no value of ${k}`);
  }
});

test('every value the F10 menu has for a row is a choice here', () => {
  let seen = 0;
  for (const [key, [k, map, name]] of Object.entries(TAKEN_ROWS)) {
    if (key === 'upscaler') continue;
    const own = engine.split(`key: "${key}"`)[1], start = extra.split(`key: "${key}"`)[1];
    const list = own ? [...own.slice(0, own.indexOf('when:')).matchAll(/\bc\("([^"]*)"/g)].map(m => m[1])
      : start ? [...start.slice(0, start.indexOf('first:')).matchAll(/\("([^"]*)",\s*"/g)].map(m => m[1]) : [];
    for (const v of list) {
      const { s, done } = taken({}, [change(key, v)]);
      assert.equal(s.More, '', `${key}=${v} has no value of ${k}`);
      assert.ok(done.length < 2);
      seen++;
    }
    assert.ok(name.startsWith('HLE_') || name.startsWith('--'), key);
  }
  assert.ok(seen > 90, `only ${seen} values read`);
});

test('a frame rate changed in the game is the choice after it, and can be put back', () => {
  const { s, done } = taken({ FrameRate: 'unlimited' }, takenRead('# a word\nframe_rate\tHLE_FRAME_RATE\t120\n'));
  assert.equal(s.FrameRate, '120');
  assert.deepEqual([done[0].k, done[0].was, done[0].now], ['FrameRate', { FrameRate: 'unlimited' }, { FrameRate: '120' }]);
  assert.ok(takenStands(s, done[0]));
  assert.equal(takenBack(s, done[0]).FrameRate, 'unlimited');
  // Changed by hand since: it stays as the player has it.
  s.FrameRate = '60';
  assert.ok(!takenStands(s, done[0]));
  assert.equal(takenBack(s, done[0]).FrameRate, '60');
});

test('the value before 40 fps went is 60 now, and numbers are written as the list has them', () => {
  assert.equal(takenValue(SPEC, 'FrameRate', '40'), '60');
  assert.equal(takenValue(SPEC, 'FrameRate', '90'), null);
  assert.equal(takenValue(SPEC, 'Exposure', '+0.5'), '0.5');
  assert.equal(takenValue(SPEC, 'Exposure', '0.0'), '0');
  assert.equal(takenValue(SPEC, 'Exposure', '+0.25'), '0.25');
  assert.equal(takenValue(SPEC, 'Exposure', '9'), null);
  assert.equal(takenValue(SPEC, 'MouseSens', '2'), '2.0');
  assert.equal(takenValue(SPEC, 'MouseSens', '1.35'), '1.35');
  assert.equal(takenValue(SPEC, 'MouseSens', 'fast'), null);
  assert.equal(takenValue(SPEC, 'StreamBudget', '2300'), '2300');
  assert.equal(takenValue(SPEC, 'StreamBudget', '2300.5'), null);
  assert.equal(takenValue(SPEC, 'Language', 'PT-br'), 'pt-BR');
  assert.equal(takenValue(SPEC, 'Output', '3840x2160'), '3840x2160');
});

test('the upscaler and its size are one choice, and DLSS beside FSR another', () => {
  const both = (up, mode) => [change('upscaler', up), change('upscaler_mode', mode)];
  let { s, done } = taken({ Fsr: 'off' }, both('fsr', 'ultra quality'));
  assert.deepEqual([s.Fsr, s.Dlss, s.More, done.length], ['ultra quality', 'auto', '', 1]);
  assert.equal(takenBack(s, done[0]).Fsr, 'off');
  ({ s, done } = taken({ Fsr: 'quality' }, both('fsr', 'quality'), RTX));
  assert.deepEqual([s.Fsr, s.Dlss, done.length], ['quality', 'off', 1]);
  ({ s, done } = taken({ Fsr: 'quality', Dlss: 'off' }, both('dlss', 'balanced'), RTX));
  assert.deepEqual([s.Fsr, s.Dlss, s.More], ['balanced', 'auto', '']);
  assert.deepEqual(takenBack(s, done[0]), start({ Fsr: 'quality', Dlss: 'off' }));
  assert.equal(taken({ Fsr: 'quality' }, both('off', 'quality')).s.Fsr, 'off');
  assert.equal(taken({ Fsr: 'quality' }, both('default', 'default')).s.Fsr, 'auto');
  // The upscaler alone put back at its default: the size stays as it was chosen.
  assert.equal(taken({ Fsr: 'quality', Dlss: 'off' }, [change('upscaler', 'default')]).s.Fsr, 'quality');
  assert.equal(taken({ Fsr: 'quality', Dlss: 'off' }, [change('upscaler', 'default')]).s.Dlss, 'auto');
  assert.equal(taken({ Fsr: 'auto' }, [change('upscaler', 'default')]).s.Fsr, 'auto');
  assert.equal(taken({ Fsr: 'off' }, [change('upscaler', 'default')]).s.Fsr, 'auto');
  // What no choice can say goes to the extra settings, in place of what was there.
  ({ s, done } = taken({ Fsr: 'quality', More: 'HLE_UPSCALER=fsr;HLE_A=1' }, both('dittosr', 'quality')));
  assert.deepEqual([s.Fsr, s.More], ['quality', 'HLE_A=1;HLE_UPSCALER=dittosr']);
  assert.deepEqual(takenBack(s, done[0]).More.split(';').sort(), ['HLE_A=1', 'HLE_UPSCALER=fsr']);
  // Both in the extra settings: both come back.
  ({ s, done } = taken({ More: 'HLE_UPSCALER=fsr;HLE_UPSCALER_SCALE=native' }, both('fsr', 'performance')));
  assert.deepEqual([s.Fsr, s.More, done.length], ['performance', '', 1]);
  assert.deepEqual(takenBack(s, done[0]).More.split(';').sort(), ['HLE_UPSCALER=fsr', 'HLE_UPSCALER_SCALE=native']);
});

test('frames added in the game under DLSS leave DLSS drawing', () => {
  const frames = v => change('frame_generation', v), dlss = change('upscaler', 'dlss');
  let { s, done } = taken({ Fsr: 'quality' }, [frames('2x')], RTX);
  assert.deepEqual([s.FrameGen, s.Fsr, s.Dlss, s.More, done.length], ['2x', 'quality', 'auto', 'HLE_UPSCALER=dlss', 1]);
  assert.deepEqual(takenBack(s, done[0]), start({ Fsr: 'quality' }));
  // In a later game the frames go again: so does the name, and DLSS draws as it does by itself.
  const later = taken(s, [frames('off')], RTX);
  assert.deepEqual([later.s.FrameGen, later.s.Dlss, later.s.More], ['off', 'auto', '']);
  assert.deepEqual(takenBack(later.s, later.done[0]), s);
  assert.equal(taken({ FrameGen: '2x', Dlss: 'off', More: 'HLE_UPSCALER=dlss' }, [frames('off')], RTX).s.More, 'HLE_UPSCALER=dlss');
  // FSR drew (another card, or DLSS off): nothing is named.
  assert.equal(taken({ Fsr: 'quality' }, [frames('2x')], { rtx: true, dlss: false }).s.More, '');
  assert.equal(taken({ Fsr: 'quality' }, [frames('2x')]).s.More, '');
  // Both changed, in either order: the same choices.
  for (const list of [[frames('2x'), dlss], [dlss, frames('2x')]]) {
    ({ s, done } = taken({ Fsr: 'quality', Dlss: 'off' }, list, RTX));
    assert.deepEqual([s.FrameGen, s.Fsr, s.Dlss, s.More], ['2x', 'quality', 'auto', 'HLE_UPSCALER=dlss']);
    assert.deepEqual(done.reduceRight(takenBack, s), start({ Fsr: 'quality', Dlss: 'off' }));
  }
  // The frames gone again: DLSS needs no name.
  assert.equal(taken({ Fsr: 'quality', Dlss: 'off', FrameGen: '2x' }, [dlss, frames('off')], RTX).s.More, '');
});

test('the last change counts, made in the game or here', () => {
  const at = (key, value, when) => Object.assign(change(key, value), { at: when }), here = { at: { FrameRate: 200, Dlss: 200 }, passed: ['Stretch'] };
  assert.equal(taken({ FrameRate: '240' }, [at('frame_rate', '60', 100)], null, here).s.FrameRate, '240');
  assert.equal(taken({ FrameRate: '240' }, [at('frame_rate', '60', 300)], null, here).s.FrameRate, '60');
  assert.equal(taken({ FrameRate: '240' }, [at('hud_scale', '100%', 100), at('exposure', '1', 100)], null, here).s.Exposure, '1');
  // (The upscaler and DLSS are one matter: an older upscaler does not come back with a newer size.)
  const { s } = taken({ Fsr: 'quality', Dlss: 'off' }, [at('upscaler', 'dlss', 100), at('upscaler_mode', 'native', 300)], RTX, here);
  assert.deepEqual([s.Fsr, s.Dlss], ['native', 'off']);
  // (Each of the two by itself: what was changed here since stays, the other is the game's.)
  const since = (s, list, made) => { const r = taken(s, list, RTX, { at: made, passed: [] }).s; return [r.Fsr, r.Dlss, r.More]; };
  assert.deepEqual(since({ Fsr: 'native', Dlss: 'off' }, [at('upscaler', 'dlss', 1000), at('upscaler_mode', 'quality', 1000)], { Dlss: 2000 }), ['quality', 'off', '']);
  assert.deepEqual(since({ Fsr: 'quality' }, [at('upscaler', 'fsr', 1000)], { Fsr: 2000 }), ['quality', 'off', '']);
  assert.deepEqual(since({ Fsr: 'quality', Dlss: 'off' }, [at('upscaler', 'dlss', 1000), at('upscaler_mode', 'native', 1000)], { Fsr: 2000, Dlss: 2000 }), ['quality', 'off', '']);
  assert.deepEqual(since({ Fsr: 'off' }, [at('upscaler', 'dittosr', 1000)], { Fsr: 2000 }), ['off', 'auto', '']);
  assert.deepEqual(since({ Fsr: 'native', Dlss: 'off' }, [at('upscaler', 'dlss', 3000), at('upscaler_mode', 'quality', 3000)], { Fsr: 2000, Dlss: 2000 }), ['quality', 'auto', '']);
  // The game's own files have what the last start passed: put back here since, it does not return.
  const old = (key, value) => Object.assign(change(key, value), { old: true });
  assert.equal(taken({}, [old('stretch', '1')], null, here).done.length, 0);
  assert.equal(taken({}, [old('stretch', '1')], null, { at: {}, passed: [] }).s.Stretch, 'on');
});

test('what was changed in the game is written before the record of it goes', () => {
  const page = read('../src/ui/index.html'), choices = read('../src/ui/choices.js');
  const cut = (text, from, to) => text.slice(text.indexOf(from), text.indexOf(to, text.indexOf(from)));
  const keep = cut(page, 'function keepChoices() {', 'function askFacts()'), valid = cut(choices, 'function choicesValid(', '// What a preset would change now');
  const sent = [], kept = {};
  const box = new Function('SPEC', 'ENGINE', 'sent', 'store', `
    let S, facts = null, run = null, gameOpenElsewhere = false, saveOwed = false, saveTimer = 0, planWanted = false, clock = 1000;
    const init = { pc: { rtx: true } }, PLAN_KEYS = new Set(), Date = { now: () => clock }, has = (o, k) => o != null && Object.prototype.hasOwnProperty.call(o, k);
    const post = m => sent.push(m), render = () => {}, askFacts = () => {}, changed = () => {}, dlssUsed = () => !!(facts && facts.dlss), serialize = () => JSON.stringify(S);
    const offered = k => SPEC.options[k], carePic = () => null, careGame = () => null, picRow = () => null;
    ${keep}\n${code}\n${valid}
    return { keepChoices, takenCame, takenStarted, choicesValid, set: (s, more) => { S = s; if (more) ({ run = run, clock = clock, facts = facts } = more); }, get: () => S };`)(SPEC, TESTS, sent, { getItem: k => kept[k] ?? null, setItem: (k, v) => { kept[k] = v; }, removeItem: k => { delete kept[k]; } });
  box.set(start({ FrameRate: 'unlimited' }));
  box.keepChoices();
  sent.length = 0;
  const text = '# told\nframe_rate\tHLE_FRAME_RATE\t60\t2000\n';
  box.takenCame({ changes: text, found: [], unseen: true });
  assert.deepEqual(sent.map(m => m.split('\n')[0]), ['save', 'menuTaken']);
  assert.equal(JSON.parse(sent[0].slice(5)).FrameRate, '60');
  assert.equal(sent[1], 'menuTaken\n' + text);
  // Chosen here while the game was open, after it: this one stays, and the record goes all the same.
  box.takenStarted();
  box.set(Object.assign(box.get(), { FrameRate: '144' }), { run: {}, clock: 3000 });
  box.keepChoices();
  sent.length = 0;
  box.takenCame({ changes: text, found: [], unseen: false });
  assert.equal(box.get().FrameRate, '144');
  assert.deepEqual(sent.map(m => m.split('\n')[0]), ['menuTaken']);
  // DLSS drew in that game: known from its start, also by a window opened after it, which has not looked yet.
  box.set(start({ Fsr: 'quality' }), { run: null, facts: { dlss: true } });
  box.takenStarted();
  box.set(box.get(), { facts: null });
  box.takenCame({ changes: 'frame_generation\tHLE_FRAME_GENERATION\t2x\t4000\n', found: [], unseen: false });
  assert.deepEqual([box.get().FrameGen, box.get().Dlss, box.get().More], ['2x', 'auto', 'HLE_UPSCALER=dlss']);
  // A preset kept with a value only the game's menu has is still one to use.
  assert.deepEqual(['ultra quality', 'quality', 'nonsense'].map(v => box.choicesValid('Fsr', v)), [true, true, false]);
  assert.deepEqual([box.choicesValid('MouseSens', '1.35'), box.choicesValid('MouseSens', '99'), box.choicesValid('Output', '1x1')], [true, false, false]);
});

test('a setting typed by hand no longer goes over what was changed in the game', () => {
  let { s, done } = taken({ More: 'HLE_FRAME_RATE=60; HLE_KEPT=1' }, [change('frame_rate', '144')]);
  assert.deepEqual([s.FrameRate, s.More], ['144', 'HLE_KEPT=1']);
  assert.deepEqual([takenBack(s, done[0]).FrameRate, takenBack(s, done[0]).More], ['title', 'HLE_KEPT=1;HLE_FRAME_RATE=60']);
  // A value no choice has, and an option with no row: the first is named, the second is the game's file's.
  ({ s, done } = taken({}, [change('frame_rate', '90')]));
  assert.deepEqual([s.FrameRate, s.More], ['title', 'HLE_FRAME_RATE=90']);
  ({ s, done } = taken({}, [change('reflex', 'on', 'HLE_REFLEX')]));
  assert.deepEqual([s, done], [start(), []]);
  ({ s, done } = taken({ More: 'HLE_REFLEX=boost' }, [change('reflex', 'on', 'HLE_REFLEX')]));
  assert.deepEqual([s.More, done[0].k], ['', 'More']);
  assert.equal(takenBack(s, done[0]).More, 'HLE_REFLEX=boost');
});

test('a Lab test keeps its own row when it has the value, and gives way when it has not', () => {
  const t = TESTS.find(x => x.values.length > 1), [a, b] = t.values;
  let { s } = taken({ LabEngine: `${t.key}=${a}` }, [change('some_option', b, t.key)]);
  assert.equal(s.LabEngine, `${t.key}=${b}`);
  ({ s } = taken({ LabEngine: `HLE_B=1;${t.key}=${a}` }, [change('some_option', 'no such value', t.key)]));
  assert.equal(s.LabEngine, 'HLE_B=1');
});

test("the default is each choice's own", () => {
  const away = { FrameRate: '120', Counter: 'fps', Exposure: '1', VehicleCamera: 'off', Window: 'borderless', Sharpening: '1', StreamBudget: '3072' };
  const { s } = taken(away, Object.entries(TAKEN_ROWS).filter(([, r]) => away[r[0]]).map(([key]) => change(key, 'default')));
  assert.deepEqual(Object.keys(away).map(k => s[k]), ['title', 'off', '0', 'on', 'window', 'off', 'auto']);
});

test("what the game's files had counts only where the launcher passed nothing", () => {
  const old = (key, value) => Object.assign(change(key, value), { old: true });
  assert.equal(taken({}, [old('resolution', '1920x1080')]).s.Output, '1920x1080');
  assert.equal(taken({ Output: '2560x1440' }, [old('resolution', '1920x1080')]).s.Output, '2560x1440');
  assert.equal(taken({ More: 'HLE_RESOLUTION=1280x720' }, [old('resolution', '1920x1080')]).s.Output, 'title');
  assert.equal(taken({}, [old('perf_overlay', '0')]).done.length, 0);
});
