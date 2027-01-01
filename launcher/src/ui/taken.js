// What the player changed in the game (the F10 menu, Alt+Enter), taken for the launcher's own choices:
// the last change counts, wherever it was made. The engine writes it beside the choices file, by its names
// (HLE_MENU_CHANGES); here each one becomes the choice it is, and what was there before can be put back.
// TAKEN-PURE-BEGIN (no page in here: launcher/tests/taken.test.mjs runs it with node)
// The menu's option -> the choice here, its values said another way there, and its engine setting.
const TAKEN_ROWS = {
  frame_rate: ['FrameRate', { 30: 'title' }, 'HLE_FRAME_RATE'], resolution: ['Output', {}, 'HLE_RESOLUTION'], display_mode: ['Window', { windowed: 'window', default: 'window' }, 'HLE_DISPLAY_MODE'],
  stretch: ['Stretch', { 0: 'off', 1: 'on' }, 'HLE_STRETCH'], hud_scale: ['HudScale', {}, 'HLE_HUD_SCALE'], hud_placement: ['HudPlacement', { 'screen edges': 'edges' }, 'HLE_HUD_PLACEMENT'],
  exposure: ['Exposure', {}, 'HLE_EXPOSURE'], upscaler: ['Fsr', {}, 'HLE_UPSCALER'], upscaler_mode: ['Fsr', {}, 'HLE_UPSCALER_SCALE'], upscaler_sharpening: ['Sharpening', {}, 'HLE_SHARPENING'],
  texture_detail: ['TextureDetail', { '1 level down': '1', '2 levels down': '2' }, 'HLE_TEXTURE_DETAIL'], frame_generation: ['FrameGen', {}, 'HLE_FRAME_GENERATION'],
  frame_generator: ['Anr', { anr: 'on', dlss: 'off', fsr: 'off', mvfg: 'off', ditto: 'off' }, 'HLE_FRAME_GENERATOR'], antilag2: ['AntiLag', {}, 'HLE_ANTILAG2'],
  fsr_version: ['FsrVersion', {}, 'HLE_FSR_VERSION'], skip_empty_lists: ['EmptyLists', { on: 'skip', off: 'send' }, 'HLE_SKIP_EMPTY_LISTS'], perf_overlay: ['Counter', { 0: 'off', mini: 'small', 1: 'medium' }, 'HLE_PERF_OVERLAY'],
  stream_budget: ['StreamBudget', {}, '--stream-budget'], console: ['Console', {}, '--console'], controls: ['Controls', {}, 'HLE_CONTROLS'], prompts: ['Prompts', {}, 'HLE_PROMPTS'], language: ['Language', {}, 'HLE_LANGUAGE'],
  sensitivity: ['MouseSens', {}, 'HLE_MOUSE_SENS'], invert_y: ['MouseInvertY', { 0: 'off', 1: 'on' }, 'HLE_MOUSE_INVERT_Y'], vehicle_auto_center: ['VehicleCamera', { 1: 'on', auto: 'pc', 0: 'off', default: 'on' }, 'HLE_VEHICLE_AUTO_CENTER'],
  keyboard_driving: ['KeyboardDriving', { 1: 'on', 0: 'off' }, 'HLE_KEYBOARD_DRIVING'], ds_triggers: ['DsTriggers', { 1: 'on', 0: 'off' }, 'HLE_DS_TRIGGERS'], ds_haptics: ['DsHaptics', { 1: 'on', 0: 'off' }, 'HLE_DS_HAPTICS'],
};
const takenHas = (o, k) => !!o && Object.prototype.hasOwnProperty.call(o, k);
// The value choice k takes for v, as the choices file writes it: one of its list, or of what it takes beside
// it (SPEC.accepts: other values, or any number between two). null: it takes no such value.
function takenValue(spec, k, v) {
  v = String(v == null ? '' : v).trim();
  if (takenHas(spec.renamedValues, k) && takenHas(spec.renamedValues[k], v)) v = spec.renamedValues[k][v];
  const also = takenHas(spec.accepts, k) ? spec.accepts[k] : null, list = Array.isArray(also) ? [...spec.options[k], ...also] : spec.options[k];
  const o = list.find(x => x[0].toLowerCase() === v.toLowerCase());
  if (o) return o[0];
  if (!also || Array.isArray(also) || !(also.whole ? /^\d+$/ : /^[-+]?\d+(\.\d+)?$/).test(v)) return null;
  const n = Number(v), same = list.find(x => Number(x[0]) === n);
  return n < also.min || n > also.max ? null : same ? same[0] : String(n);
}
// The upscaler and the size it draws at are one choice here (Fsr), and NVIDIA's in place of AMD's another
// (Dlss); one that neither can say is named in the extra settings (`extra`). frames: generated ones are
// added, under which the launcher has AMD FSR draw unless NVIDIA's is named.
function takenUpscaler(spec, s, up, mode, rtx, frames) {
  const size = mode == null ? null : takenValue(spec, 'Fsr', mode === 'default' ? 'performance' : mode), on = size || (s.Fsr === 'off' ? 'performance' : s.Fsr);
  if (up == null) return s.Fsr === 'off' ? {} : { Fsr: mode === 'default' && s.Fsr === 'auto' ? 'auto' : on };
  if (up === 'off') return { Fsr: 'off' };
  // (Only the upscaler back at its default: the size chosen stays.)
  if (up === 'default') return { Fsr: mode === 'default' || (mode == null && s.Fsr === 'off') ? 'auto' : on, Dlss: 'auto' };
  if (up === 'dlss' && rtx) return Object.assign({ Fsr: on, Dlss: 'auto' }, frames ? { extra: up } : {});
  if (up === 'fsr') return rtx ? { Fsr: on, Dlss: 'off' } : { Fsr: on };
  return { Fsr: on, extra: up };
}
const takenPairs = t => String(t || '').split(';').map(x => x.trim()).filter(Boolean), takenName = p => p.split('=')[0].trim();
// The lines the engine wrote: option, engine setting, value and when (ms since 1970), with tabs between.
const takenRead = text => String(text || '').split(/\r?\n/).filter(l => l && !l.startsWith('#')).map(l => l.split('\t')).filter(p => p.length >= 3 && p[0].trim()).map(p => ({ key: p[0].trim(), name: p[1].trim(), value: p[2].trim(), at: Number(p[3]) || 0 }));
// Whether choice k was made here after `at` (0: not known when). here: { at: { choice: when }, passed: [choice] }.
const takenNewer = (here, k, at) => !!here && at > 0 && takenHas(here.at, k) && here.at[k] > at;
// Whether a choice made here counts over c: made after it, or passed by the last start, which is then where
// the game's own files have it from. (The upscaler is two choices here, each looked at by itself: takenIn.)
function takenLate(here, c) {
  const k = takenHas(TAKEN_ROWS, c.key) ? TAKEN_ROWS[c.key][0] : '';
  if (!here || !k) return false;
  return c.old ? here.passed.includes(k) : c.key !== 'upscaler' && takenNewer(here, k, c.at);
}
// The choices s with `list` taken in: { s, done }. Of `old` ones (found in the game's own files, set there
// before the launcher took changes) only those whose choice is still at its default: until now they counted.
// tests: the Lab's, whose own list says a value again. done: what each changed, for putting it back.
// pc: { rtx, dlss }: an NVIDIA RTX card, and its DLSS drew in the game that just ran. here: as takenLate has it.
function takenIn(spec, tests, s, list, pc, here) {
  s = Object.assign({}, s);
  const rtx = !!(pc && pc.rtx), done = [], by = {};
  list = list.filter(c => !takenLate(here, c));
  for (const c of list) by[c.key] = c.value;
  // The upscaler's two choices made here since: the size goes by the later of the game's two rows, NVIDIA's by its first.
  const when = key => Math.max(0, ...list.filter(c => c.key === key).map(c => c.at || 0));
  const newer = { Fsr: takenNewer(here, 'Fsr', Math.max(when('upscaler'), when('upscaler_mode'))), Dlss: takenNewer(here, 'Dlss', when('upscaler')) };
  const frames = (by.frame_generation == null ? s.FrameGen : by.frame_generation === 'default' ? 'off' : takenValue(spec, 'FrameGen', by.frame_generation)) !== 'off';
  const inField = (f, name) => takenPairs(s[f]).find(p => takenName(p) === name) || '';
  const without = (f, name) => { s[f] = takenPairs(s[f]).filter(p => takenName(p) !== name).join(';'); };
  for (const c of list) {
    const row = takenHas(TAKEN_ROWS, c.key) ? TAKEN_ROWS[c.key] : null, name = c.name || (row && row[2]) || '', named = /^HLE_\w+$/.test(name), k = row && row[0];
    const had = named ? { More: inField('More', name), LabEngine: inField('LabEngine', name) } : { More: '', LabEngine: '' };
    if (c.old && (!row || c.value === 'default' || had.More || had.LabEngine || s[k] !== spec.options[k][0][0])) continue;
    // The size with its upscaler, in one step.
    const upscaler = c.key === 'upscaler' || c.key === 'upscaler_mode';
    if (c.key === 'upscaler' && newer.Fsr && newer.Dlss) continue;
    const more = [], less = [], names = [name], dlss = inField('More', 'HLE_UPSCALER');
    let to = {}, lab = '';
    const test = had.LabEngine && (tests || []).find(t => t.key === name);
    if (test && test.values.includes(c.value)) lab = name + '=' + c.value;
    else if (upscaler) {
      to = takenUpscaler(spec, s, by.upscaler, by.upscaler_mode, rtx, frames);
      for (const f of ['Fsr', 'Dlss']) if (newer[f]) delete to[f];
      if (to.extra && c.key === 'upscaler' && !newer.Dlss && !(newer.Fsr && s.Fsr === 'off')) more.push(name + '=' + to.extra);
      delete to.extra;
    }
    else if (row) {
      const v = takenHas(row[1], c.value) ? row[1][c.value] : c.value === 'default' || c.value === '' ? spec.options[k][0][0] : takenValue(spec, k, c.value);
      if (v != null) to[k] = v; else if (named) more.push(name + '=' + c.value);
      // Frames added under NVIDIA's DLSS: it goes on drawing, as it did in the game. Without them it needs no name.
      if (k === 'FrameGen' && rtx && by.upscaler == null && (frames ? pc.dlss && !dlss : dlss === 'HLE_UPSCALER=dlss' && s.Dlss !== 'off' && s.Fsr !== 'off')) {
        names.push('HLE_UPSCALER');
        (frames ? more : less).push('HLE_UPSCALER=dlss');
      }
    }
    const was = {}, now = {}, gone = { More: [], LabEngine: [] }, put = { More: [], LabEngine: [] };
    for (const f of Object.keys(to)) if (s[f] !== to[f]) { was[f] = s[f]; now[f] = s[f] = to[f]; }
    for (const f of ['More', 'LabEngine']) if (had[f]) { without(f, name); gone[f].push(had[f]); }
    for (const p of less) { without('More', takenName(p)); gone.More.push(p); }
    for (const [f, p] of [['LabEngine', lab], ...more.map(p => ['More', p])]) if (p) { s[f] = [...takenPairs(s[f]), p].join(';'); put[f].push(p); }
    if (['More', 'LabEngine'].every(f => gone[f].join() === put[f].join()) && !Object.keys(now).length) continue;
    // Two of the menu's for one choice here (the upscaler, its size): one line, from the first of them.
    const d = k && done.find(x => x.k === k);
    if (d) { d.was = Object.assign({}, was, d.was); Object.assign(d.now, now); for (const f of ['More', 'LabEngine']) { d.gone[f].push(...gone[f]); d.put[f].push(...put[f]); } d.names.push(...names); }
    else done.push({ k: k || (gone.LabEngine.length ? 'LabEngine' : 'More'), names, value: c.value, was, now, gone, put });
  }
  return { s, done };
}
// The choices s with one of them put back as it was; whether it still stands (nothing changed by hand since).
function takenBack(s, d) {
  s = Object.assign({}, s);
  for (const f of Object.keys(d.was)) if (s[f] === d.now[f]) s[f] = d.was[f];
  for (const f of ['More', 'LabEngine']) {
    if (d.gone[f].length || d.put[f].length) s[f] = [...takenPairs(s[f]).filter(p => !d.names.includes(takenName(p))), ...d.gone[f]].join(';');
  }
  return s;
}
const takenStands = (s, d) => Object.keys(d.now).every(f => s[f] === d.now[f]);
// TAKEN-PURE-END

// The ones taken after the last game, each with a line under its row until it is put away, put back, changed
// by hand or played with.
let takenList = [];
try { const v = JSON.parse(store.getItem('hle-f10-taken') || 'null'); if (Array.isArray(v) && v.every(d => d && d.k && d.was && d.now && Array.isArray(d.names) && [d.gone, d.put].every(x => x && Array.isArray(x.More) && Array.isArray(x.LabEngine)))) takenList = v; } catch (e) { /* none */ }
function takenKeep(list) {
  takenList = list;
  if (list.length) store.setItem('hle-f10-taken', JSON.stringify(list)); else store.removeItem('hle-f10-taken');
}
const takenNow = () => takenList.filter(d => takenStands(S, d));
// The choices made here while a game is open, and when; those the last start passed (away from their default); and
// whether NVIDIA's DLSS drew in it (null: not known then).
let takenHere = { at: {}, passed: [], dlss: null };
try { const v = JSON.parse(store.getItem('hle-f10-here') || 'null'); if (v && v.at && typeof v.at === 'object' && Array.isArray(v.passed)) takenHere = v; } catch (e) { /* none */ }
function takenHereKeep(v) {
  takenHere = v;
  store.setItem('hle-f10-here', JSON.stringify(v));
}
const takenChoices = [...new Set(Object.values(TAKEN_ROWS).map(r => r[0])), 'Dlss'];
let takenLast = null;        // the choices as last kept
// The choices are being kept: which of them changed since the last time.
function takenMark() {
  const now = Object.fromEntries(takenChoices.map(k => [k, S[k]]));
  const made = takenLast && (run || gameOpenElsewhere) ? takenChoices.filter(k => now[k] !== takenLast[k]) : [];
  takenLast = now;
  if (made.length) takenHereKeep(Object.assign({}, takenHere, { at: Object.assign({}, takenHere.at, Object.fromEntries(made.map(k => [k, Date.now()]))) }));
}
// A game starts with the choices as they are.
function takenStarted() {
  takenKeep([]);
  takenMark();
  takenHereKeep({ at: {}, passed: takenChoices.filter(k => S[k] !== SPEC.options[k][0][0]), dlss: facts ? dlssUsed() : null });
}
// The window's answer to menuGet: the engine's file, and what the game's own files have that was not seen yet.
function takenCame(m) {
  const list = takenRead(m.changes), keys = list.map(c => c.key);
  for (const f of Array.isArray(m.found) ? m.found : []) if (!keys.includes(f[0]) && takenHas(TAKEN_ROWS, f[0])) list.push({ key: f[0], name: TAKEN_ROWS[f[0]][2], value: String(f[1]), old: true });
  // (At this window's opening its own look at DLSS has not come yet: what that start had counts.)
  const dlss = typeof takenHere.dlss === 'boolean' ? takenHere.dlss : dlssUsed();
  const got = takenIn(SPEC, ENGINE, S, list, { rtx: !!(init && init.pc && init.pc.rtx), dlss }, takenHere);
  if (got.done.length) {
    S = got.s;
    takenKeep([...takenList.filter(d => !got.done.some(x => x.k === d.k)), ...got.done]);
    if (got.done.some(d => PLAN_KEYS.has(d.k))) planWanted = true;
    // Written before the engine's own record of it goes (menuTaken).
    keepChoices();
    flush();
    render();
  }
  if (list.length || m.unseen) post('menuTaken\n' + (m.changes || ''));
}
function takenUndo(list) {
  for (const d of list) S = takenBack(S, d);
  takenKeep(takenList.filter(d => !list.includes(d)));
  changed();
}
const takenAway = list => { takenKeep(takenList.filter(d => !list.includes(d))); render(); };
// What a value of it is called: the list's own words, or the engine setting for the ones with no row.
function takenShown(d, side) {
  if (d.k !== 'More' && d.k !== 'LabEngine') {
    const v = has(d[side], d.k) ? d[side][d.k] : null;
    if (v != null) return choicesBare(presetShown(d.k, v));
    if (has(d[side], 'Dlss')) return d[side].Dlss === 'off' ? 'AMD FSR' : 'NVIDIA DLSS';
  }
  const p = side === 'was' ? d.gone : d.put;
  return [...p.More, ...p.LabEngine].join(', ') || (side === 'now' ? d.names[0] + '=' + d.value : '');
}
