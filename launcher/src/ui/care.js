// When something goes wrong, and going back: the repairs after a match, what was changed and its undo,
// what the last match ran out of, and the update page. main.rs page() pastes this file into index.html's
// script; its looks are in citrone.css. What the program never answers for is not shown.

let careHere = false;       // the program repairs and keeps a history (`init` has `stable`)
let careStable = null;      // the settings that held: { when, minutes, changes: [{ key, from, to }] }
let careBusy = null;        // the repair under way: 'nomods', 'cache', 'stable'
let careBusyTimer = 0;
let careBack = null;        // what the repair under way changes, for its Undo
let carePrev = null;        // the version before this one, still here: { version, when }
let careSkips = false;      // the program remembers a version to skip
let careSkip = '';          // that version
let careWhy = null;         // why the last update did not work: { text, fix }
let careGoing = 'update';   // what the update page is doing, or did last: 'update' or 'back'

// ---------------------------------------------------------------------------------------------
// Names and values, of the launcher's choices and of the game's own settings alike.
const careGame = k => (LAB || []).find(x => x.key === k);
const carePic = k => PIC_KEYS.includes(k);
function careName(k) {
  if (has(SPEC.options, k) || SPEC.texts.includes(k) || k === 'WarmPreset') return tr(nameOf(k));
  if (k === 'distance') return tr('Detail distance');
  const e = careGame(k) || engineEntry(k) || (pic && (pic.rows || []).find(r => r.key === k));
  return e ? tr(e.label) : has(PRESET_NAMES, 'pic:' + k) ? tr(PRESET_NAMES['pic:' + k]) : k;
}
function careShown(k, v) {
  v = v == null ? '' : String(v);
  if (has(SPEC.options, k)) return v === '' ? '\u2013' : presetShown(k, v);
  if (k === 'WarmPreset') return has(SPEC.warmPresets, v) ? tr(SPEC.warmPresets[v].name) : v;
  const e = engineEntry(k);
  if (e) { const i = e.values.indexOf(v); return v === '' ? tr("the release's own") : i >= 0 && e.labels && e.labels[i] ? tr(e.labels[i]) : v; }
  if (carePic(k) || careGame(k)) return v === '' || v === 'default' ? tr("the game's own") : v === 'on' ? tr('On') : v === 'off' ? tr('Off') : v;
  if (v === '') return tr(has(FOUND, k) ? 'found by itself' : 'not set');
  // A path by its last part, a long text by its beginning: the whole is on hover.
  if (/[\\/]/.test(v) && k !== 'More') v = v.replace(/[\\/]+$/, '').split(/[\\/]/).pop();
  return v.length > 40 ? v.slice(0, 38) + '\u2026' : v;
}
// What it is now; null when that is not known (or the name is not one of ours).
function careValue(k, inside) {
  if (inside) { const v = enginePairs(S[inside])[k]; return v == null ? '' : v; }
  if (has(S, k)) return S[k];
  if (k === 'distance') return lab ? labValue(DIST_KEYS[0]) : null;
  if (carePic(k)) return pic ? (pic.values && pic.values[k]) || 'default' : null;
  return careGame(k) && lab ? labValue(k) : null;
}
function careSet(k, v, inside) {
  if (inside) {
    const m = enginePairs(S[inside]);
    if (v === '') delete m[k]; else m[k] = v;
    S[inside] = Object.entries(m).map(([a, b]) => a + '=' + b).join(';');
    changed();
  } else if (has(S, k)) setChoice(k, v);
  else if (k === 'distance') for (const d of DIST_KEYS) labSet(d, v);
  else if (carePic(k)) picSet(k, v);
  else if (careGame(k)) labSet(k, v);
}
// The game's own file is not written while the game runs.
const careGameKey = k => !has(S, k) && (k === 'distance' || carePic(k) || !!careGame(k));
const careSame = (k, a, b) => sameValue(String(a == null ? '' : a), String(b == null ? '' : b));
// Two lists of tests (NAME=value;NAME=value) are told test by test, the detail distance once.
function careSplit(list) {
  const out = [];
  for (const c of list || []) {
    if (!c || !c.key) continue;
    if (c.key !== 'LabEngine' && c.key !== 'More') { out.push({ key: String(c.key), from: c.from, to: c.to }); continue; }
    const a = enginePairs(c.from), b = enginePairs(c.to);
    for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) if (a[k] !== b[k]) out.push({ key: k, from: a[k] || '', to: b[k] || '', inside: c.key });
  }
  const [near, far] = DIST_KEYS.map(k => out.findIndex(c => c.key === k));
  if (near >= 0 && far >= 0 && careSame('', out[near].to, out[far].to) && careSame('', out[near].from, out[far].from)) { out[near].key = 'distance'; out.splice(far, 1); }
  return out;
}
// "Texture detail: Full -> One level lower", its words apart.
function careChange(c) {
  return h('div', { class: 'care-change', title: [c.from, c.to].map(v => (v == null || v === '' ? '\u2013' : v)).join(' \u2192 ') },
    h('b', null, careName(c.key)), h('span', null, careShown(c.key, c.from)), h('i', { 'aria-hidden': 'true' }, '\u2192'), h('span', { class: 'to' }, careShown(c.key, c.to)));
}
// A time from the program: seconds, or words of its own.
function careWhen(t, short) {
  if (typeof t !== 'number') return String(t || '');
  const day = dayText(t).replace(/^(Today|Yesterday|Oggi|Ieri)$/, w => (short ? w : w.toLowerCase()));
  return short ? day : L(`${day}, ${clock(t * 1000)}`, `${day}, ${clock(t * 1000)}`);
}

// ---------------------------------------------------------------------------------------------
// Undo after each change: one line at the foot, replaced by the next. What changed is found by comparing
// the choices with what they were, so it holds for a row, a preset or a whole tab put back.
let careWas = null;
let carePending = [];
let careTick = 0;
let careUndoing = false;
function careSeen() { careWas = Object.assign({}, S); }
// From changed(), before the page is drawn.
function careChanged() {
  if (!careWas) { careSeen(); return; }
  for (const k of Object.keys(S)) if (S[k] !== careWas[k]) carePending.push({ key: k, from: careWas[k], to: S[k] });
  careSeen();
  // The presets have an Undo of their own beside them.
  if (presetBusy) carePending = [];
  careSoon();
}
// From labSet and picSet, before they write.
function careNote(k, to) {
  const from = careValue(k);
  if (from != null && from !== to) { carePending.push({ key: k, from, to }); careSoon(); }
}
function careSoon() { clearTimeout(careTick); careTick = setTimeout(careTell, 0); }
function careTell() {
  const list = careSplit(carePending).filter(c => !careSame(c.key, c.from, c.to));
  carePending = [];
  const undone = careUndoing;
  careUndoing = false;
  if (!list.length || !init || init.shot || init.setup) return;
  if (undone) { carePop([h('b', null, 'Undone'), h('span', null, list.length === 1 ? careName(list[0].key) + ': ' + careShown(list[0].key, list[0].to) : 'Everything is as it was.')], { ms: 3000 }); return; }
  carePop(list.length === 1 ? [h('b', null, careName(list[0].key)), h('span', null, careShown(list[0].key, list[0].to))]
    : h('b', null, L(`${list.length} settings changed`, `${list.length} impostazioni cambiate`)), { undo: list });
}
function careUndo(list) {
  careUndoing = true;
  for (const c of list) careSet(c.key, c.from == null ? '' : c.from, c.inside);
  careSoon();
  // The list it was put back from says so too, once the choices are written.
  if (modal && modal.body === careHistoryBody) setTimeout(() => post('history'), 1200);
}

let carePopTimer = 0;
function carePopEnd() { clearTimeout(carePopTimer); const p = document.getElementById('care-pop'); if (p) p.remove(); }
function carePop(words, o) {
  carePopEnd();
  o = o || {};
  const wait = () => { clearTimeout(carePopTimer); carePopTimer = setTimeout(carePopEnd, o.ms || 7000); };
  const box = h('div', { class: 'care-pop' + (o.bad ? ' bad' : ''), id: 'care-pop', role: 'status', onpointerenter: () => clearTimeout(carePopTimer), onpointerleave: wait },
    h('div', { class: 't' }, words),
    o.undo ? h('button', { class: 'ghost small', id: 'care-undo', onclick: () => { carePopEnd(); careUndo(o.undo); } }, 'Undo') : null,
    h('button', { class: 'x', 'aria-label': 'Close', onclick: carePopEnd }, '\u2715'));
  // Over the long works, and over Diagnostics' output when it is folded.
  const jobs = document.getElementById('jobs'), panel = document.querySelector('.outpanel:not(.open)');
  box.style.bottom = 16 + (jobs ? jobs.offsetHeight : 0) + (panel ? panel.offsetHeight : 0) + 'px';
  document.getElementById('app').append(box);
  wait();
}

// ---------------------------------------------------------------------------------------------
// The repairs: one click each, on the last match when it ended badly and in Diagnostics.
function careStableNow() {
  if (!careStable || careStable.when == null) return [];
  // What it is now may have moved since the program said it.
  return careSplit(careStable.changes).map(c => { const now = careValue(c.key, c.inside); return now == null ? c : Object.assign(c, { from: now }); }).filter(c => !careSame(c.key, c.from, c.to));
}
function careRepair(what, changes) {
  if (careBusy || run) return;
  keepNow();
  careBusy = what;
  careBack = changes || null;
  clearTimeout(careBusyTimer);
  careBusyTimer = setTimeout(() => { if (careBusy === what) { careBusy = null; carePop(h('span', null, 'No answer yet. Look here again in a moment.'), { bad: true }); render(); } }, what === 'cache' ? 600000 : 60000);
  render();
  post('repair\n' + what);
}
function careRepaired(m) {
  clearTimeout(careBusyTimer);
  careBusy = null;
  let undo = careBack;
  careBack = null;
  if (typeof m.settings === 'string') {
    const mods = S.Mods;
    clearTimeout(saveTimer);
    saveTimer = 0;
    saveOwed = false;
    S = parseChoices(m.settings);
    setLang(S.LauncherLanguage);
    if (!undo && m.what === 'nomods' && S.Mods !== mods) undo = [{ key: 'Mods', from: mods, to: S.Mods }];
  }
  careSeen();
  if (m.ok) {
    planWanted = true;
    if (labAsked) post('labGet');
    if (picAsked) post('picGet');
    if (m.what === 'cache') askCaches();
    askFacts();
  }
  render();
  // A long work already said that it is done, in its own place.
  if (m.ok && m.what === 'cache' && [...jobsSeen.values()].some(j => j.done && j.ok)) return;
  const own = { nomods: 'Mods are off. Your files stay where they are.', cache: 'The shader cache is empty. The next start makes it again.', stable: 'Your last good settings are back.' };
  carePop(h('span', null, m.text || (m.ok ? own[m.what] || 'Done.' : 'That did not work.')), { bad: !m.ok, undo: m.ok && undo && undo.length ? undo : null, ms: m.ok ? 9000 : 14000 });
}

// Home's button on a crash: the program's own message, through the same questions and the same Undo.
function careDo(message) {
  // The log pack has its own box, which says how it went.
  if (message === 'logPack') { logPack = { busy: true }; problem(); post(message); return; }
  const what = /^repair\n(nomods|cache|stable)$/.exec(String(message));
  if (!what || !careHere) { post(message); return; }
  const f = careFixes(true).find(x => x.what === what[1]);
  if (f) f.click(); else careRepair(what[1]);
}

function careStableAsk(changes) {
  dialog({ title: 'Put these settings back?', note: L(`As they were ${careHeld()}.`, `Com'erano ${careHeld()}.`),
    body: () => h('div', { class: 'care-changes' }, changes.map(careChange)),
    foot: () => [h('button', { class: 'ghost', onclick: () => dialog(null) }, 'Not now'),
      h('button', { class: 'primary', id: 'care-stable-yes', disabled: !!run, onclick: () => { dialog(null); careRepair('stable', changes); } }, 'Put them back')] });
}
// When the settings that held were kept: "30 December, 42 minutes in the game".
function careHeld() {
  const min = Math.round(Number(careStable.minutes) || 0), day = careWhen(careStable.when);
  return min ? L(`${day}, after ${min} minutes of play`, `${day}, dopo ${min} minuti di gioco`) : day;
}
function careFixes(crash) {
  if (!careHere) return [];
  const changes = careStableNow(), n = changes.length, out = [];
  if (n) out.push({ what: 'stable', title: 'Last good settings', text: L(`Kept ${careHeld()}. ${n === 1 ? 'One has' : n + ' have'} changed since.`, `Tenute ${careHeld()}. Da allora ${n === 1 ? 'ne è cambiata una' : 'ne sono cambiate ' + n}.`),
    label: 'Put them back', click: () => careStableAsk(changes), list: crash ? changes : null });
  else if (!crash) out.push({ what: 'stable', title: 'Last good settings', text: careStable && careStable.when != null ? L(`Kept ${careHeld()}. They are the ones you have now.`, `Tenute ${careHeld()}. Sono quelle che hai ora.`)
    : 'None yet. They are kept by themselves after a good match of five minutes or more.' });
  // With no mod in the last match there is nothing to leave out.
  const mods = last && last.report && last.report.mods;
  if (S.Mods !== 'off' && !(crash && Array.isArray(mods) && !mods.length)) out.push({ what: 'nomods', title: 'Without mods', text: 'Turns them off for the next starts. Their files stay.', label: 'Turn mods off', click: () => careRepair('nomods') });
  out.push({ what: 'cache', title: 'Fresh shader cache', text: 'For wrong colours, or a stop at the same place. The next start is a long one.', label: 'Empty it',
    click: () => ask('Empty the shader cache? The next start makes it again, as the first one did: about half an hour at the menu.', 'Empty it', 'Not now', () => careRepair('cache')) });
  return out;
}
function careFixButton(f) {
  if (!f.label) return null;
  if (careBusy === f.what) return h('div', { class: 'waitline care-wait' }, slice(24), h('span', null, 'Working'));
  return h('button', { class: 'ghost small', id: 'care-' + f.what, disabled: !!careBusy || !!run || gameOpenElsewhere, title: run || gameOpenElsewhere ? 'Close the game first' : null, onclick: f.click }, f.label);
}

// ---------------------------------------------------------------------------------------------
// What the last match ran out of, and the mods that did not load.
function careMemory() {
  const m = last && !last.preload && last.report && last.report.memory;
  return m && (Number(m.card) > 0 || Number(m.ram) > 0) ? { card: Number(m.card) || 0, ram: Number(m.ram) || 0 } : null;
}
function careMemoryDone() { return !!(propDone && last && propDone.log === propKey() && careMemory()); }
// The one thing to lower first when the card's memory ran out, as the presets see the cards: High world
// detail wants 14 GB; then the textures, then the size the game draws at. Locked ones stay.
const careDown = (k, list) => { const i = list.indexOf(presetReal(k)); return !locks.has(k) && i >= 0 && i + 1 < list.length ? { k, from: S[k], to: list[i + 1] } : null; };
function careLower(mb) {
  const world = careDown('Console', ['series-x', 'series-s']);
  return (mb && mb < 13.5 * 1024 && world) || careDown('TextureDetail', ['full', '1', '2']) || world || careDown('Fsr', ['native', 'quality', 'balanced', 'performance']);
}
function careMemoryStep() {
  const m = careMemory();
  return m && m.card ? careLower((init && init.pc && Number(init.pc.cardMB)) || 0) : null;
}
const careTimes = n => (n === 1 ? L('once', 'una volta') : L(`${n} times`, `${n} volte`));
// proposals() asks here first: null when the card's memory was enough.
function careProposals() {
  const m = careMemory();
  if (!m || !m.card) return null;
  const s = careMemoryDone() ? null : careMemoryStep();
  return s ? [Object.assign(s, { why: L(`The card ran out of memory ${careTimes(m.card)} in the last match: this gives the most of it back.`, `Nell'ultima partita la memoria della scheda è finita ${careTimes(m.card)}: questo ne libera di più.`) })] : [];
}
function careBadMods() {
  const l = last && !last.preload && last.report && last.report.mods;
  return Array.isArray(l) ? l.filter(x => x && x.ok === false) : [];
}
function careStrip(level, id, title, text, ...acts) {
  return h('div', { class: 'strip ' + level, id }, h('div', { class: 't' }, h('b', null, title), h('span', { class: 'whole selectable' }, text)), acts.some(Boolean) ? h('div', { class: 'a' }, acts) : null);
}
function careMemoryStrip() {
  presetCheck();
  const m = careMemory();
  if (!m) return null;
  const b = (id, label, click, off) => h('button', { class: 'act', id, disabled: !!off, onclick: click }, label);
  if (m.card) {
    if (careMemoryDone()) {
      const c = propDone.changes[0];
      return careStrip('ok', 'care-memory', L('Lowered for the next match', 'Abbassato per la prossima partita'), `${careName(c.k)}: ${careShown(c.k, c.to)}. ` + tr('The next match says whether it is enough.'), b('care-memory-undo', 'Undo', propUndo, run));
    }
    const s = careMemoryStep();
    return careStrip('warn', 'care-memory', L(`Video memory ran out ${careTimes(m.card)}`, `Memoria video finita ${careTimes(m.card)}`),
      s ? [tr('That is a pause each time. Lower this first:'), ' ', h('b', { class: 'care-plain' }, careName(s.k)), `, ${careShown(s.k, s.from)} \u2192 ${careShown(s.k, s.to)}.`]
        : 'That is a pause each time. The settings are already low: close what else draws on this card.',
      s ? b('care-memory-lower', 'Lower it', () => propApply([s]), run || presetBusy) : null);
  }
  const short = mem && mem.short;
  return careStrip('warn', 'care-memory', L(`Windows ran out of memory ${careTimes(m.ram)}`, `Windows ha finito la memoria ${careTimes(m.ram)}`),
    short ? 'The page file is too small for this PC.' : 'Close the browser and other large programs before you play.', short ? b('care-memory-page', 'Look at it', () => go('system')) : null);
}
function careModsStrip() {
  const bad = careBadMods();
  if (!bad.length) return null;
  return h('div', { class: 'strip warn', id: 'care-mods' }, h('div', { class: 't' }, h('b', null, bad.length === 1 ? 'A mod did not load' : L(`${bad.length} mods did not load`, `${bad.length} mod non caricate`)),
    bad.slice(0, 6).map(x => h('span', { class: 'whole selectable' }, h('b', { class: 'care-plain' }, String(x.name || '\u2013')), x.error ? [': ', x.error] : null)),
    bad.length > 6 ? h('span', null, L(`and ${bad.length - 6} more`, `e altre ${bad.length - 6}`)) : null),
    !TABS.library.away ? h('div', { class: 'a' }, h('button', { class: 'act', id: 'care-mods-open', onclick: () => go('library') }, 'Look at them')) : null);
}
// The number Windows gave, as those who write the engine look for it.
function careCode() {
  const n = last && last.exit != null ? Number(last.exit) : last ? Number(last.code) : 0;
  if (!Number.isFinite(n) || !n) return '';
  return n < 0 || n > 0xffff ? '0x' + (n >>> 0).toString(16).toUpperCase().padStart(8, '0') : String(n);
}
// Home's drawer `match`: the page's own account, with the ways out under what went wrong.
function careMatch(parts) {
  if (!last || !Array.isArray(parts)) return parts;
  const crash = !run && crashWhy(), code = crash ? careCode() : '', fixes = crash ? careFixes(true) : [];
  const out = parts.slice(), foot = out.pop();
  out.splice(2, 0, careMemoryStrip(), careModsStrip(), fixes.length ? h('div', { class: 'care-fixes', id: 'care-fixes' }, h('h3', null, 'If it happens again'),
    fixes.map(f => h('div', { class: 'care-fix' }, h('div', { class: 't' }, h('b', null, f.title), h('span', null, f.text), f.list ? h('div', { class: 'care-changes' }, f.list.slice(0, 3).map(careChange),
      f.list.length > 3 ? h('span', null, L(`and ${f.list.length - 3} more`, `e altre ${f.list.length - 3}`)) : null) : null), careFixButton(f)))) : null);
  if (code) out.push(h('div', { class: 'note selectable', id: 'care-code' }, tr('For a report, the code is') + ' ', h('span', { class: 'care-mono' }, code)));
  out.push(foot);
  return out;
}
matchBody = (own => () => careMatch(own()))(matchBody);

// ---------------------------------------------------------------------------------------------
// The one small line on Home's card: what the last match ran out of, a message to everyone, or what is new.
let careShut = {};
try { careShut = JSON.parse(store.getItem('hle-care-shut') || '{}') || {}; } catch (e) { careShut = {}; }
function careShutNow(what, v) {
  careShut[what] = v;
  store.setItem('hle-care-shut', JSON.stringify(careShut));
  render();
}
function careWord() { return upd && typeof upd.note === 'string' ? upd.note.trim().slice(0, 600) : ''; }
function careWordText() { return careWord().split(/\r?\n+/).filter(Boolean).map(t => h('p', { class: 'lead selectable' }, t)); }
function careWordOpen() {
  const t = careWord();
  dialog({ title: 'A message for everyone', body: careWordText, foot: () => [h('button', { class: 'primary', id: 'care-word-ok', onclick: () => { dialog(null); careShutNow('word', t); } }, 'Got it')] });
}
function carePill() {
  const one = (id, text, click, shut) => h('span', { class: 'pill news', id }, h('button', { id: id + '-open', onclick: click }, text), h('button', { class: 'x', id: id + '-hide', 'aria-label': 'Hide', onclick: shut }, '\u2715'));
  const trouble = !crashWhy() && last && careShut.match !== propKey() && !careMemoryDone() && (careMemory() ? tr(careMemory().card ? 'Video memory ran out' : 'Windows ran out of memory') : careBadMods().length ? tr('A mod did not load') : '');
  if (trouble) return one('care-pill', trouble, () => openSheet('match'), () => careShutNow('match', propKey()));
  const t = careWord();
  return t && careShut.word !== t ? one('care-word', tr('A message for everyone'), careWordOpen, () => careShutNow('word', t)) : null;
}
newsPill = (own => () => carePill() || own())(newsPill);

// ---------------------------------------------------------------------------------------------
// What was changed, day by day, each with its way back.
let careItems = null;       // the last `history`
let careItemsAt = 0;
let careMost = 30;
const careScrolls = {};
// A dialog is drawn again with the page: where it was read to is kept here.
function careScroller(name, node) {
  node.addEventListener('scroll', () => { careScrolls[name] = node.scrollTop; });
  Promise.resolve().then(() => { if (careScrolls[name]) node.scrollTop = careScrolls[name]; });
  return node;
}
function careHistory() {
  careItems = null;
  careItemsAt = Date.now();
  careMost = 30;
  careScrolls.history = 0;
  if (!picAsked) { picAsked = true; post('picGet'); }
  if (!labAsked) { labAsked = true; post('labGet'); }
  post('history');
  setTimeout(() => { if (!careItems) render(); }, 6200);
  dialog({ title: 'Your changes', note: 'What was changed here and in the game, the newest first.', body: careHistoryBody });
}
const CARE_BY = { f10: 'in the game', preset: 'by a preset', repair: 'by a repair' };
function careHistoryBody() {
  if (!careItems) return Date.now() - careItemsAt > 6000 ? h('p', { class: 'lead' }, 'The list did not come. Close this and open it again.') : h('div', { class: 'waitline' }, slice(34), h('span', null, 'One moment'));
  if (!careItems.length) return h('p', { class: 'lead' }, 'Nothing yet. From now on every change is written here.');
  // What was changed in one go stays together.
  const groups = [];
  for (const it of careItems) {
    const g = groups[groups.length - 1], by = String(it.by || 'page').toLowerCase();
    if (g && g.by === by && Math.abs(g.at - it.at) <= 2) g.raw.push(it); else groups.push({ at: Number(it.at) || 0, by, raw: [it] });
  }
  const list = h('div', { class: 'care-history' });
  let day = '';
  for (const [i, g] of groups.slice(0, careMost).entries()) {
    const items = careSplit(g.raw), d = careWhen(g.at, true);
    if (!items.length) continue;
    if (d !== day) { day = d; list.append(h('div', { class: 'care-day' }, d)); }
    // Back only where something is known to be away from what it was.
    const back = items.filter(c => { const now = careValue(c.key, c.inside); return now != null && !careSame(c.key, now, c.from); });
    const shut = !!run && back.some(c => careGameKey(c.key));
    list.append(h('div', { class: 'care-item' }, h('span', { class: 'care-at' }, clock(g.at * 1000)),
      h('div', { class: 't' }, items.map(careChange), has(CARE_BY, g.by) ? h('span', { class: 'note' }, CARE_BY[g.by]) : null),
      back.length ? h('button', { class: 'ghost small', id: 'care-back-' + i, disabled: shut, title: shut ? 'Close the game first' : null, onclick: () => careUndo(back) }, 'Put back') : null));
  }
  if (groups.length > careMost) list.append(h('button', { class: 'ghost small care-more', id: 'care-history-more', onclick: () => { careMost += 60; render(); } }, 'Show older ones'));
  return careScroller('history', list);
}

// Diagnostics has the repairs first, Settings the way to the changes: from renderTab().
SEC.Repairs = ['undo', 'For when something goes wrong.'];
SEC['Your changes'] = ['log', 'What was changed, and the way back.'];
function careSections(p, q, groups, names, counts) {
  if (!careHere || (p !== 'diagnostics' && p !== 'settings')) return;
  const found = words => !q || words.some(w => w.includes(q) || tr(w).toLowerCase().includes(q));
  const changes = () => h('div', { class: 'row' }, h('div', { class: 'what' }, h('div', { class: 'name' }, 'History'), h('div', { class: 'note' }, 'Every setting changed here, in the game or by a preset, with its day and a way back.')),
    h('button', { class: 'ghost', id: 'care-history', onclick: careHistory }, 'Show the changes'));
  if (p === 'settings') {
    if (!found(['history', 'your changes', 'undo'])) return;
    const at = names.indexOf('Updates and privacy'), i = at < 0 ? names.length : at;
    groups.splice(i, 0, secBox(p, 'Your changes', h('div', { class: 'card' }, changes()), 0));
    names.splice(i, 0, 'Your changes');
    counts.splice(i, 0, 0);
    return;
  }
  if (!found(['repairs', 'history', 'undo', 'crash', 'last good settings', 'without mods', 'fresh shader cache'])) return;
  groups.unshift(secBox(p, 'Repairs', h('div', { class: 'card' }, careFixes(false).map(f => h('div', { class: 'row' }, h('div', { class: 'what' }, h('div', { class: 'name' }, f.title), h('div', { class: 'note' }, f.text)), careFixButton(f))), changes()), 0));
  names.unshift('Repairs');
  counts.unshift(0);
}

// ---------------------------------------------------------------------------------------------
// The log pack, read before it is made: the same cleaned text that goes in it.
let carePack = null;        // the last `logPreview`
let carePackAt = 0;
let carePackFile = 0;
let carePackText = null;    // { of, node }: a long text is laid out once
function problemExtra() {
  return careHere ? h('button', { class: 'ghost', id: 'care-read', disabled: !!run || !!(logPack && logPack.busy), onclick: carePackOpen }, 'Read it first') : null;
}
function carePackOpen() {
  carePack = null;
  carePackAt = Date.now();
  carePackFile = 0;
  carePackText = null;
  post('logPreview');
  setTimeout(() => { if (!carePack) render(); }, 20200);
  dialog({ title: 'What goes in the pack', wide: true, note: 'The text as it leaves this PC: names, folders and addresses are already taken out.', body: carePackBody,
    foot: () => [h('button', { class: 'ghost', id: 'care-read-back', onclick: problem }, 'Back'),
      h('button', { class: 'primary', id: 'care-read-pack', disabled: !!run || !(carePack && carePack.ok), onclick: () => { logPack = { busy: true }; problem(); post('logPack'); } }, 'Make the pack')] });
}
const careSize = n => (n >= 1048576 ? L((n / 1048576).toFixed(1), (n / 1048576).toFixed(1).replace('.', ',')) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB');
function carePackBody() {
  const p = carePack, files = p && Array.isArray(p.files) ? p.files : [];
  if (!p) return Date.now() - carePackAt > 20000 ? h('p', { class: 'lead' }, 'The text did not come. Go back and try again.') : h('div', { class: 'waitline' }, slice(34), h('span', null, 'Taking your names out'));
  if (!p.ok || !files.length) return careStrip('bad', 'care-read-bad', 'Nothing to read', p.text || 'There is no log yet: play once first.');
  const f = files[Math.min(carePackFile, files.length - 1)], text = String(f.text || ''), bytes = Number(f.bytes) || 0;
  if (!carePackText || carePackText.of !== f) { carePackText = { of: f, node: h('pre', { class: 'outtext selectable', id: 'care-read-text', tabindex: '0' }) }; carePackText.node.textContent = plain(text); careScrolls.pack = 0; }
  const part = bytes > text.length * 1.2 && text.length > 1000;
  return [h('div', { class: 'care-files' }, files.length > 1 ? h('div', { class: 'seg', role: 'radiogroup', 'aria-label': tr('Files') }, files.slice(0, 8).map((x, i) => h('button', { class: x === f ? 'on' : null, id: 'care-file-' + i, role: 'radio', 'aria-checked': String(x === f), onclick: () => { carePackFile = i; render(); } }, String(x.name)))) : h('b', null, String(f.name)),
    h('span', { class: 'note' }, part ? L(`${careSize(text.length)} of ${careSize(bytes)} shown`, `${careSize(text.length)} di ${careSize(bytes)}`) : careSize(bytes || text.length))), careScroller('pack', carePackText.node)];
}

// ---------------------------------------------------------------------------------------------
// Updating: what it keeps, a version to skip, why it failed, and the way back.
const careSkipped = () => !!(upd && upd.state === 'available' && careSkip && careSkip === upd.latest);
function careSkipNow(v) {
  careSkip = v;
  post('skipVersion' + (v ? '\n' + v : ''));
  render();
}
const careVersion = u => u.latestShort || u.latest || '';
// What an update leaves as it is, each line only when it is known.
function careKeeps(u, long) {
  const line = (ok, t) => h('div', { class: 'care-keep' + (ok ? '' : ' warn') }, h('span', { class: 'tick' }, ok ? icon('check') : '!'), h('span', null, t));
  return h('div', { class: 'care-keeps' }, line(true, u.copiesSaves === true ? 'Your saves and settings stay, and the saves are copied first.' : 'Your saves and settings stay.'),
    u.keepsShaders === true ? line(true, 'Your shaders stay: the next start is as quick as before.') : u.keepsShaders === false ? line(false, 'The shaders are made again: the first start after it is a long one.') : null,
    line(true, 'If a step fails, the version you have stays.'),
    long ? h('div', { class: 'note' }, 'It takes a few minutes. You cannot play meanwhile, and the launcher opens again by itself.') : null);
}
// What building takes and this PC has not (launcher.ps1's getsMB, needs[].get; terms: some of it has its maker's terms):
// the update gets it first, into the copy's own folder.
function careGets(u) {
  if (!u || !(u.getsMB > 0)) return null;
  const names = (u.needs || []).filter(n => n.get > 0).map(n => tr(n.name)).join(', ');
  const link = (what, name) => h('button', { class: 'linkish', id: 'care-' + what, style: 'color:var(--accent);text-decoration:underline', onclick: () => post('open\n' + what) }, name);
  return h('div', { class: 'note', id: 'care-gets' }, h('div', null, L(`Some of the tools for building are not on this PC. They are downloaded first, into Citrone's own folder; nothing is installed in Windows: ${names}, ${u.getsMB} MB.`,
    `Su questo PC manca qualche strumento per compilare. Si scarica per primo, nella cartella di Citrone, senza installare niente in Windows: ${names}, ${u.getsMB} MB.`)),
    u.terms ? h('div', { style: 'margin-top:6px' }, "These two come under their maker's terms. Going on means that you accept them:", ' ', link('toolsTerms', 'C++ compiler'), ' · ', link('sdkTerms', 'Windows SDK')) : null);
}
// The question before a build that has to get some of it first. False: nothing to get, so nothing asked here.
function careAskTools(u, title, yes, go) {
  if (!u || !(u.getsMB > 0)) return false;
  dialog({ title, body: () => [careGets(u), h('p', { class: 'lead' }, 'It takes a few minutes, and you cannot play meanwhile. If a step fails, what you have stays.')],
    foot: () => [h('button', { class: 'ghost', onclick: () => dialog(null) }, 'Not now'), h('button', { class: 'primary', id: 'care-tools-yes', disabled: !!run || !!updRun, onclick: () => { dialog(null); go(); } }, yes)] });
  return true;
}
function careUpdateGo() { careGoing = 'update'; updDone = null; careWhy = null; updRun = { state: null, lines: [] }; render(); post('updateNow'); }
// From askUpdate(), for a new version (a rebuild keeps the page's own question).
function careAskUpdate(u) {
  if (u.state !== 'available') return false;
  dialog({ title: L(`Update to ${careVersion(u)}?`, `Aggiornare a ${careVersion(u)}?`), body: () => [careKeeps(u), careGets(u), h('p', { class: 'lead' }, 'It takes a few minutes. You cannot play meanwhile, and the launcher opens again by itself.')],
    foot: () => [h('button', { class: 'ghost', onclick: () => dialog(null) }, 'Not now'), h('button', { class: 'primary', id: 'care-update-yes', disabled: !!run || !!updRun, onclick: () => { dialog(null); careUpdateGo(); } }, 'Update now')] });
  return true;
}
function careAskBack() {
  dialog({ title: L(`Go back to ${carePrev.version}?`, `Tornare alla ${carePrev.version}?`), body: () => [h('p', { class: 'lead' }, 'Your saves and settings stay. The launcher closes and opens again as it was; the first start may have shaders to make.')],
    foot: () => [h('button', { class: 'ghost', onclick: () => dialog(null) }, 'Not now'),
      h('button', { class: 'primary', id: 'care-rollback-yes', disabled: !!run || !!updRun, onclick: () => { dialog(null); careGoing = 'back'; updDone = null; careWhy = null; updRun = { state: null, lines: [] }; render(); post('rollback'); } }, 'Go back')] });
}
// Home's line for an update that did not work: what helps, when it is known.
function careUpdateSays() { return careWhy ? [careWhy.text, careWhy.fix].filter(Boolean).map(tr).join(' ') : ''; }
// From progressPane(): the failure with its remedy.
function careFailed() {
  return careStrip('bad', 'care-failed', careWhy && careWhy.text ? careWhy.text : careGoing === 'back' ? 'Going back did not work.' : 'The update did not work.', [careWhy && careWhy.fix ? tr(careWhy.fix) + ' ' : '', tr('The version you had is still the one that runs.')],
    h('button', { class: 'act', id: 'care-failed-details', onclick: () => showUpdateDetails(updDone.lines) }, 'Details'));
}
// The update page of a ready-made copy: one card that says where you are and has the one button for it.
function careUpdates(u) {
  const busy = !!updRun, skipped = careSkipped(), fresh = !!u && u.state === 'available', mine = (u && u.head) || (init && init.version) || '';
  const shut = updateWhy();
  const failed = !busy && !!updDone && updDone.code !== 0 && !updDone.engine, going = busy && !updRun.engine;
  const good = u && ['current', 'ahead'].includes(u.state);
  const head = going && careGoing === 'back' && carePrev ? L(`Going back to ${carePrev.version}`, `Ritorno alla ${carePrev.version}`) : going && fresh ? L(`Getting ${careVersion(u)}`, `Prendo la ${careVersion(u)}`) : updChecking ? 'Looking for a new version' : updError ? 'Not checked' : !u ? 'Not checked yet' : fresh ? (skipped ? L(`You skipped ${careVersion(u)}`, `Hai saltato la ${careVersion(u)}`) : L(`${careVersion(u)} is out`, `È uscita la ${careVersion(u)}`)) : good ? 'You have the newest' : u.text;
  const sub = going ? (mine ? L(`You have ${mine}.`, `Hai la ${mine}.`) : '') : updError && !updChecking ? updError : skipped ? 'The next one will be offered as usual.' : fresh ? (mine ? L(`You have ${mine}.`, `Hai la ${mine}.`) : '') + (u.count > 0 ? ' ' + L(u.count === 1 ? 'One change since.' : `${u.count} changes since.`, u.count === 1 ? 'Una novità da allora.' : `${u.count} novità da allora.`) : '')
    : mine ? L(`This is ${mine}.`, `Questa è la ${mine}.`) : '';
  const word = careWord();
  return [word ? h('div', { class: 'card pane', id: 'care-word-card' }, h('h2', { class: 'disp' }, 'A message for everyone'), careWordText()) : null,
    h('div', { class: 'card pane care-update', id: 'care-update' },
      h('div', { class: 'care-top' }, h('div', { class: 't' }, h('h2', { id: 'update-state', class: 'disp' + (fresh && !skipped && !going ? ' new' : '') }, head), sub ? h('p', { class: 'lead' }, sub) : null),
        going ? null : h('div', { class: 'btnrow' },
          fresh ? h('button', { class: skipped ? 'ghost' : 'primary', id: 'update-now', disabled: !u.canUpdate || busy || !!shut, title: shut || null, onclick: careUpdateGo }, failed && careGoing === 'update' ? 'Try again' : 'Update now') : null,
          careSkipButton(u, busy),
          h('button', { class: 'ghost', id: 'update-check', disabled: updChecking || busy, onclick: checkUpdates }, updChecking ? 'Checking\u2026' : 'Check again'))),
      progressPane(), shut && fresh && !busy ? h('div', { class: 'note', style: 'color:var(--warn)' }, shut) : null,
      fresh && !busy && !skipped && !failed ? careKeeps(u, true) : null,
      !busy && Array.isArray(u && u.needs) ? u.needs.filter(n => !n.ok).map(n => careStrip('warn', null, n.name, n.fix)) : null,
      u && u.source && !busy && !failed ? h('div', { class: 'note' }, L(`Updates come from ${u.source}.`, `Gli aggiornamenti arrivano da ${u.source}.`)) : null,
      careBackLine(busy))];
}
function careSkipButton(u, busy) {
  if (!u || u.state !== 'available' || !careSkips || busy) return null;
  const skipped = careSkipped();
  return h('button', { class: 'ghost', id: 'care-skip', onclick: () => careSkipNow(skipped ? '' : u.latest) }, skipped ? 'Offer it again' : 'Skip this version');
}
function careBackLine(busy) {
  if (!carePrev || !carePrev.version || busy) return null;
  const when = carePrev.when ? careWhen(carePrev.when, true).replace(/^\D/, w => w.toLowerCase()) : '';
  return h('div', { class: 'care-prev', id: 'care-prev' }, h('span', null, when ? L(`Did it run better before? ${carePrev.version}, used until ${when}, is still here.`, `Prima andava meglio? La ${carePrev.version}, usata fino ${/^\d/.test(when) ? 'al' : 'a'} ${when}, è ancora qui.`) : L(`Did it run better before? ${carePrev.version} is still here.`, `Prima andava meglio? La ${carePrev.version} è ancora qui.`)),
    h('button', { class: 'ghost small', id: 'care-rollback', disabled: !!run || gameOpenElsewhere, title: run || gameOpenElsewhere ? 'Close the game first' : null, onclick: careAskBack }, L(`Go back to ${carePrev.version}`, `Torna alla ${carePrev.version}`)));
}

// ---------------------------------------------------------------------------------------------
// The program's messages this file answers, after home.js's (true: mine alone).
function careMessage(m) {
  // Whatever the page takes in from the program is not a change made here.
  Promise.resolve().then(() => { const a = document.activeElement; if (!(a && /^text-/.test(a.id || ''))) careSeen(); });
  switch (m.kind) {
    case 'init':
      careHere = has(m, 'stable') && !m.setup;
      careStable = m.stable || null;
      carePrev = m.previous || null;
      careSkips = has(m, 'skipped');
      careSkip = m.skipped || '';
      return false;
    case 'stable': careStable = m.when == null ? null : m; render(); return true;
    case 'repaired': careRepaired(m); return true;
    case 'history': careItems = Array.isArray(m.items) ? m.items.filter(x => x && x.key) : []; if (modal && modal.body === careHistoryBody) render(); return true;
    case 'logPreview': carePack = m; carePackFile = 0; if (modal && modal.body === carePackBody) render(); return true;
    case 'updateStarted': careWhy = null; return false;
    case 'updateDone': careWhy = m.code !== 0 && m.why && m.why.text ? m.why : null; return false;
  }
  return false;
}
