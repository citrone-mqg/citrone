// Choosing: one search over every page, only what was changed, the explanation at the right with what the
// engine really gets, what stands in a choice's way with the button that solves it, the card's memory, what
// was changed inside the game, what is new, and the player's own presets. main.rs page() pastes this file
// into index.html's script; its looks are in citrone.css. What the program never answers for is not shown.

const CHOICES_WIDE = matchMedia('(min-width:1000px)');
const CHOICES_SIDE = ['graphics', 'game', 'lab'];   // the pages with the explanation at the right
const choicesSide = () => CHOICES_WIDE.matches && (CHOICES_SIDE.includes(page) || choicesFinding());
CHOICES_WIDE.addEventListener('change', () => { if (init) render(); });

let choicesOnly = false;     // only what was changed, of every page
let choicesMenu = false;     // the three dots open
let choicesAt = '';          // the row the explanation is about ('': what you get)
let choicesPlace = '';       // the page drawn last
let choicesLoads = false;    // the pane shows what weighs on the card's memory
let choicesMost = 0;         // results shown past the first thirty

// The program's facts are about the settings it read: after a change they wait for its next look.
let choicesLooked = '';
const choicesFresh = () => choicesLooked === JSON.stringify(S);
const choicesFinding = () => choicesOnly || query.trim().length > 1;
const choicesPlain = s => String(s == null ? '' : s).replace(/[^\x00-\x7f]/g, c => c.normalize('NFD')[0]).toLowerCase();
const choicesBare = t => String(t).replace(/\s*\((?=[^()]*(?:automatic|default|predefinit|follows what|segue quel|series ))[^()]*\)$/i, '');

// ---------------------------------------------------------------------------------------------
// Every row there is, on every page: { id, page, group, name, draw, changed, ... }
const CHOICES_NAMES = { '#render': 'What you get', '#distance': 'Detail distance', '#ffx': "Get AMD's DLLs", '#dlss': "Get NVIDIA's DLSS", '#anr': "Get Apex's frame generation", '#pc': 'This PC', '#nvheap': 'NVIDIA shader memory',
  '#plan': 'In the cache', '#logs': 'Logs folder', '#play': 'The start line', '#icon': 'Launcher icon', '#zoom': 'Text size', '#window': 'Window size and place', '#effects': 'Movement',
  '#privacy': 'What goes out', '#logpack': 'Make the log pack', '#files': "Citrone's own files", '#game': 'The game', '#place': 'Citrone', '#shortcuts': 'Desktop shortcut', '#uninstall': 'Uninstall' };
// Other words people look for, in both languages: a row is found by them too, and says so.
const CHOICES_WORDS = {
  Output: '4k|1440p|1080p|2160p|size|pixels|definition|definizione|grandezza|sharp|nitido|ultrawide|21:9', Window: 'fullscreen|schermo intero|finestra|borderless|bordi|alt tab|exclusive|esclusivo', Hdr: 'high dynamic range|colours|colors|colori|brightness|luminosita|sdr',
  HudScale: 'minimap|map|mappa|hud|gps', HudPlacement: 'minimap|map|mappa|hud|gps', Stretch: 'black bars|bande nere|aspect ratio|proporzioni|21:9', NoTearing: 'vsync|v-sync|sync|torn|strappi|freesync|g-sync|vrr',
  HdrMaxNits: 'peak|nits|luminance|luminosita', HdrPaperWhite: 'nits|hud|luminosita', FrameRate: 'fps|limit|cap|limite|fotogrammi|frame limiter|unlock|sbloccare|hz|60|120',
  FrameGen: 'fg|afmf|generated|generati|fps|multi frame|fluid|fluido|smooth', AntiLag: 'latency|latenza|input lag|ritardo|delay', Exposure: 'gamma|dark|scuro|bright|luminoso|night|notte',
  Counter: 'fps counter|contatore|overlay|f9|statistics|statistiche|monitor', Fsr: 'fsr|dlss|super resolution|render scale|internal resolution|risoluzione interna|sharpness|quality|performance|native|upscaler',
  Dlss: 'super resolution|upscaling|rtx|geforce|quality', Anr: 'anr|apex|neural rendering|fg|generated|generati|fps|fluid|fluido|gtx 1660|3060|low end', FsrVersion: 'redstone|fsr4|ghosting|scie', Sharpening: 'sharpness|sharp|nitidezza|blurry|sfocato|cas|rcas',
  Console: 'details|dettagli|quality|qualita|preset|lod|vram|low|high|basso|alto|world', TextureDetail: 'textures|vram|video memory|memoria video|blurry|sfocate|mip', Controls: 'gamepad|pad|joystick|keyboard|tastiera|mouse|controller',
  Prompts: 'glyphs|icone|buttons|tasti|playstation', MouseSens: 'sensitivity|sensibilita|speed|velocita|aim|mira', MouseInvertY: 'inverted|invertito|axis|asse', VehicleCamera: 'driving|guida|auto center|centra|car|visuale',
  KeyboardDriving: 'wasd|guida|car|auto|throttle|brake', DsTriggers: 'dualsense|ps5|grilletti|l2|r2', DsHaptics: 'dualsense|ps5|rumble|vibrazione|haptics', GameLanguage: 'subtitles|sottotitoli|italian|italiano|english|text|testo',
  Language: 'overlay|italian|italiano|english', SkipMovies: 'logos|loghi|intro|cutscene|filmati|video|skip|saltare', LauncherLanguage: 'italian|italiano|english|translate|traduzione', AutoBackup: 'saves|salvataggi|copy|copia|restore',
  Notify: 'toast|sound|suono|avvisi', CheckUpdates: 'version|versione|new|automatic|internet', KeepLogs: 'delete|cancella|disk|space|spazio|clean|pulizia', NoRayTracing: 'rtx|dxr|rt|gtx', Preset: 'automatic|optimize|ottimizza|auto tune',
  Cores: 'cpu|affinity|affinita|x3d|ccd|processore|stutter|scatti', EmptyLists: 'gpu|speed|fps', StreamBudget: 'vram|video memory|memoria video|streaming|missing|pop-in', WarmPreset: 'shaders|compile|stutter|scatti|cache',
  PipelineThreads: 'shaders|compile|compilare|cpu', DriverCache: 'shaders|stutter|scatti|ram', LogFile: 'report|segnalare|problem|debug', FrameTimes: 'benchmark|1% low|csv|graph|grafico', Build: 'debug|release|engine', Mods: 'mod|plugin|asi|dll|script',
  More: 'hle_|environment|variabili|arguments|argomenti|command line|parametri|flags', Exe: 'game path|percorso|folder|cartella|locate|trova', Config: 'toml|path|percorso', FidelityFX: 'fsr|dll|path|percorso', DataDir: 'saves|salvataggi|folder|cartella',
  '#render': 'internal resolution|risoluzione interna|effective|effettivo', '#pic:crowd_density': 'people|persone|npc|pedestrians|pedoni|gente|cpu|density', '#pic:traffic_density': 'cars|auto|vehicles|veicoli|cpu|density',
  '#pic:motion_blur': 'blur|sfocatura|movimento|blurry', '#pic:taa': 'antialiasing|anti-aliasing|aa|edges|bordi|scalette|jaggies', '#pic:scaling_mode': 'internal resolution|risoluzione interna|scala', '#pic:sync_interval': 'vsync|v-sync',
  '#distance': 'lod|draw distance|distanza|view|pop-in|grass|erba|objects|oggetti|far', '#zoom': 'font|big|grande|dpi|scale|carattere', '#effects': 'animations|animazioni|motion|slow|lento', '#logpack': 'report|bug|segnala|discord|developers|zip',
  '#shortcuts': 'icon|collegamento|desktop|start menu', '#uninstall': 'remove|elimina|delete|cancella',
};

// Whether a row is away from what a new copy has. (The page's own rowChanged leaves the game's file out.)
function choicesChangedRow(k) {
  if (k === 'LauncherLanguage') return false;
  if (k === '#distance') return !!lab && labValue(DIST_KEYS[0]) !== 'default' && !sameValue(labValue(DIST_KEYS[0]), ownValue(lab, DIST_KEYS[0]) || '1');
  if (k === 'More') return !!S.More.trim();
  return rowChanged(k);
}
// (Asked for by every button of the menu at the left: worked out once for each drawing.)
let choicesDrawing = false, choicesKept = null;
render = (own => () => { choicesDrawing = true; choicesKept = null; try { own(); } finally { choicesDrawing = false; choicesKept = null; } })(render);
function choicesItems() { return choicesDrawing ? choicesKept || (choicesKept = choicesItemsNow()) : choicesItemsNow(); }
function choicesItemsNow() {
  const out = [];
  for (const p of ['graphics', 'game', 'settings', 'system', 'diagnostics']) {
    for (const [group, keys] of TABS[p].groups) {
      for (const k of keys) {
        if (k.startsWith('\u00a7') || (k === 'WarmPreset' && Object.keys(SPEC.warmPresets).length < 2) || !rowShown(k)) continue;
        const r = k.startsWith('#pic:') ? picRow(k.slice(5)) : null;
        out.push({ id: k, page: p, group, name: r ? r.label : k.startsWith('#pic:') ? PRESET_NAMES[k.slice(1)] || k.slice(5).replace(/_/g, ' ') : CHOICES_NAMES[k] || nameOf(k),
          draw: () => row(k, false), changed: () => choicesChangedRow(k), key: k.startsWith('#') ? k.slice(k.indexOf(':') + 1) : k + ' ' + choicesEngineName(k), fact: k.startsWith('#') && !k.startsWith('#pic:') ? k : '',
          words: CHOICES_WORDS[k], values: has(SPEC.options, k) ? offered(k).map(o => o[1]) : [], about: r ? [r.about] : k.startsWith('#') ? [] : [choicesHelp(k, true), (IT && IT.notes[k]) || ''] });
      }
    }
  }
  for (const x of LAB || []) {
    const here = labInGraphics(x), set = labValue(x.key) !== 'default';
    if (!here && !(labInLab(x) && (testerMode || set) && (!['f', 'x'].includes(levelOf('game:' + x.key)) || set))) continue;
    out.push({ id: 'lab:' + x.key, page: here ? 'graphics' : 'lab', group: here ? groupOf('game:' + x.key) : x.group, name: x.label, draw: () => labRowNode(x), changed: () => set, key: x.key, values: [], about: [x.about], advanced: here });
  }
  for (const e of ENGINE || []) {
    const set = engineNamed(e);
    if (!set && !(testerMode && cardFits(cardOf('eng:' + e.key)) && !['f', 'x'].includes(levelOf('eng:' + e.key)))) continue;
    out.push({ id: 'eng:' + e.key, page: 'lab', group: e.group || '', name: e.label, draw: () => choicesEngineRow(e), changed: () => set, key: e.key, values: e.labels || [], about: [e.about, e.look || ''] });
  }
  return out;
}
// Places that are no setting: found by the search, opened with their button.
function choicesPlaces() {
  const at = (id, p, name, words, note, open) => (has(TABS, p) && !TABS[p].away ? { id: 'place:' + id, page: p, group: '', name, words, values: [], about: [], key: '', place: true, changed: () => false,
    draw: () => h('div', { class: 'row' }, h('div', { class: 'what' }, h('div', { class: 'name' }, name), h('div', { class: 'note' }, note)), h('button', { class: 'ghost', id: 'choices-open-' + id, onclick: () => { query = ''; (open || (() => go(p)))(); } }, 'Open')) } : null);
  return [at('saves', 'saves', 'Saves', 'backup|backups|restore|ripristinare|import|importa|slot|salvataggi|copy|autosave', 'Your saves, their copies, and saves from elsewhere.'),
    at('updates', 'updates', 'Update', 'version|versione|new|changelog|novita|download|aggiornamento', 'This version, the newest one and what changed.'),
    at('photos', 'library', 'Photos and mods', 'pictures|foto|immagini|screenshot|mod|plugin|gallery|galleria', 'The pictures you took in the game, and your mods.'),
    at('caches', 'system', 'Caches', 'cache|shaders|empty|svuota|delete|disk|spazio|stutter|scatti', 'What the game keeps between starts, and emptying it.'),
    at('memory', 'system', 'Memory', 'ram|page file|file di paging|virtual memory|memoria virtuale|crash', "This PC's memory and the page file."),
    typeof careHistory === 'function' && typeof careHere !== 'undefined' && careHere ? at('history', 'settings', 'Your changes', 'history|storia|undo|annulla|before|prima|cronologia', 'What was changed, day by day, each with its way back.', () => { render(); careHistory(); }) : null,
    choicesOwn ? at('presets', 'graphics', 'Your presets', 'profile|profilo|preset|save settings|share|condividi|export|import|esporta|importa', 'Your settings kept under a name, to go back to or to share.', () => { render(); choicesOwnOpen(); }) : null,
    at('problem', 'settings', 'Report a problem', 'bug|crash|help|aiuto|segnala|log|support', 'A zip of the last match, cleaned, for those who fix it.', () => { render(); problem(); })].filter(Boolean);
}

// ---------------------------------------------------------------------------------------------
// Search: every word must be somewhere in a row; the best place comes first, and the row says which it was.
function choicesFind(t, w, loose) {
  for (let i = t.indexOf(w); i >= 0; i = t.indexOf(w, i + 1)) if (loose || !i || !/[a-z0-9]/.test(t[i - 1])) return i;
  return -1;
}
const choicesBoth = t => (IT && has(IT.exact, t) ? [t, IT.exact[t]] : [t]);
function choicesMatch(it, words) {
  let rank = 0, why = null;
  for (const w of words) {
    let r = null;
    const hit = (n, list, kind, loose) => { if (!r) for (const t of list) if (t && choicesFind(choicesPlain(t), w, loose) >= 0) { r = { n, kind, text: t }; return; } };
    hit(0, choicesBoth(it.name), 'name', w.length > 2);
    hit(1, (it.words || '').split('|'), 'word');
    hit(2, (it.values || []).flatMap(choicesBoth), 'choice');
    if (!r && it.fact && matches(it.fact, w)) r = { n: 2, kind: 'name' };
    hit(3, [TABS[it.page].title, it.group].flatMap(choicesBoth), 'place');
    hit(4, [it.key], 'key', w.length > 2);
    if (w.length > 2) hit(5, it.about.flatMap(choicesBoth), 'about');
    if (!r) return null;
    if (!why || r.n > rank) { rank = r.n; why = Object.assign({ w }, r); }
  }
  return { it, rank: rank + (rank === 0 && !choicesPlain(tr(it.name)).startsWith(words[0]) ? .5 : 0), why };
}
// A text with the words looked for marked in it.
function choicesMarked(t, words) {
  const p = choicesPlain(t), out = [];
  let at = 0;
  while (at < t.length) {
    let best = -1, len = 0;
    for (const w of words) { const i = p.slice(at).search(new RegExp((w.length > 2 ? '' : '(?<![a-z0-9])') + w.replace(/[^\w]/g, '\\$&'))); if (i >= 0 && (best < 0 || i < best)) { best = i; len = w.length; } }
    if (best < 0) break;
    out.push(document.createTextNode(t.slice(at, at + best)), h('mark', null, document.createTextNode(t.slice(at + best, at + best + len))));
    at += best + len;
  }
  out.push(document.createTextNode(t.slice(at)));
  return out;
}
function choicesWhy(m, words) {
  const { kind, text, w } = m.why;
  if (kind === 'word') return [L('also called', 'detto anche') + ' ', choicesMarked(text, words)];
  if (kind === 'choice') return [L('has the choice', 'ha la scelta') + ' ', choicesMarked(choicesBare(text), words)];
  if (kind === 'key') return [L('its name in the files', 'il suo nome nei file') + ' ', choicesMarked(text.split(' ').find(x => choicesPlain(x).includes(w)) || text, words)];
  if (kind !== 'about') return null;
  const i = choicesFind(choicesPlain(text), w), from = i > 34 ? text.lastIndexOf(' ', i - 26) + 1 : 0, to = text.length > i + 52 ? text.lastIndexOf(' ', i + 52) : text.length;
  return ['\u201c' + (from ? '\u2026' : ''), choicesMarked(text.slice(from, to), words), (to < text.length ? '\u2026' : '') + '\u201d'];
}
function choicesHit(it, words, m) {
  const rows = [it.draw()].flat(3).filter(Boolean);
  if (!rows.length) return null;
  if (words.length) for (const r of rows) {
    const n = r.querySelector('.name'), t = n && n.firstChild;
    if (t && t.nodeType === 3) t.replaceWith(...choicesMarked(t.textContent, words));
  }
  const why = m && choicesWhy(m, words);
  return h('div', { class: 'choices-hit' },
    words.length ? h('div', { class: 'choices-from' }, it.place ? h('span', null, L('A page', 'Una pagina')) : h('button', { class: 'choices-where', title: 'Go to it', onclick: () => choicesGo(it) }, tr(TABS[it.page].title), it.group ? [' \u203a ', tr(it.group)] : null),
      why ? h('span', { class: 'choices-why', 'data-cut': 'ok' }, why) : null) : null, rows);
}
// What takes the page's place while something is looked for, or while only the changed are shown.
function choicesFound() {
  choicesAsk();
  const q = choicesPlain(query.trim()), words = q.length > 1 ? q.split(/\s+/).slice(0, 6) : [];
  let list = [...choicesItems(), ...(choicesOnly ? [] : choicesPlaces())];
  if (choicesOnly) list = list.filter(it => it.changed());
  const found = words.length ? list.map(it => choicesMatch(it, words)).filter(Boolean).sort((a, b) => a.rank - b.rank) : list.map(it => ({ it }));
  const scroll = h('div', { class: 'scroll choices-results', 'data-scroll': 'choices-' + (words.length ? 'q' : 'only') });
  if (!found.length) {
    scroll.append(h('div', { class: 'choices-nothing' }, slice(64, 0), h('b', null, words.length ? 'Nothing by that name' : 'Nothing changed'),
      h('span', null, words.length ? (choicesOnly ? 'Not among the ones you changed.' : 'Try one word, in English or in Italian: fps, blur, shadows, map.') : 'Every setting is as it comes.'),
      choicesOnly && words.length ? h('button', { class: 'ghost small', id: 'choices-all', onclick: () => { choicesOnly = false; render(); } }, 'Look in all of them') : null));
    return { n: 0, scroll };
  }
  if (words.length) {
    const most = 30 + choicesMost;
    scroll.append(h('div', { class: 'card' }, found.slice(0, most).map(m => choicesHit(m.it, words, m))));
    if (found.length > most) scroll.append(h('button', { class: 'ghost', id: 'choices-more', style: 'align-self:center', onclick: () => { choicesMost += 60; render(); } }, L(`Show ${found.length - most} more`, `Mostra altre ${found.length - most}`)));
  } else {
    for (const p of Object.keys(TABS)) {
      const mine = found.filter(m => m.it.page === p);
      if (mine.length) scroll.append(h('section', { class: 'sec' }, h('button', { class: 'choices-page', title: 'Open this page', onclick: () => { choicesOnly = false; go(p); render(); } }, icon(TABS[p].icon), h('span', { class: 'secname' }, tr(TABS[p].title)), h('span', { class: 'n' }, String(mine.length))),
        h('div', { class: 'card' }, mine.map(m => choicesHit(m.it, [])))));
    }
  }
  return { n: found.length, scroll };
}
// The row itself, on its own page.
function choicesGo(it) {
  if (typeof it === 'string') it = choicesItems().find(x => x.id === it);
  if (!it) return;
  query = ''; choicesOnly = false; choicesMenu = false;
  if (sheet) sheet = null;
  if (modal && modal.kind === 'node') modal = null;
  renderModal();
  const hidden = ['graphics', 'settings'].includes(it.page) && !showAdvanced && !it.changed() && (it.advanced || rowIsAdvanced(it.id) || it.id === '#ffx');
  if (it.page === 'lab') { labPart = it.id.startsWith('eng:') ? 'engine' : 'game'; labGroup = ''; labOnlyChanged = false; }
  shut.delete(it.page + ':' + it.group);
  if (hidden) { showAdvanced = true; store.setItem('hle-advanced', '1'); }
  go(it.page);
  choicesAt = choicesTold(it.id) ? it.id : '';
  render();
  const e = document.querySelector(`#main [data-choice="${it.id}"]`);
  if (!e) return;
  e.scrollIntoView({ block: 'center' });
  e.classList.add('choices-here');
  const c = [...e.querySelectorAll('.ctl button.on,.ctl select'), ...e.querySelectorAll('button,select,input')].find(x => x.offsetParent && !x.disabled);
  if (c) c.focus({ preventScroll: true });
}
// The game's own settings are read once, when a page first needs them.
function choicesAsk() {
  if (!picAsked) { picAsked = true; post('picGet'); }
  if (!labAsked) { labAsked = true; post('labGet'); }
}

// ---------------------------------------------------------------------------------------------
// Who else decides a row: the extra settings, a Lab test, Windows' own environment.
const CHOICES_ENGINE = { Console: '--console', StreamBudget: '--stream-budget', Dlss: '' };
function choicesEngineName(k) {
  if (has(CHOICES_ENGINE, k)) return CHOICES_ENGINE[k];
  const m = has(SPEC.options, k) && /HLE_[A-Z0-9_]+/.exec(SPEC.help[k] || '');
  return m ? m[0] : '';
}
function choicesForced(k) {
  if (!has(SPEC.options, k)) return null;
  const told = facts && facts.forced && facts.forced[k], name = String((told && told.by) || choicesEngineName(k));
  for (const from of ['More', 'LabEngine']) {
    const m = enginePairs(S[from]);
    if (name && has(m, name.toUpperCase())) return { name: name.toUpperCase(), value: m[name.toUpperCase()], from };
  }
  // Said by the program and not found here: it is Windows' own, so there is nothing here to press.
  return told && told.by && choicesFresh() ? { name, value: String(told.value == null ? '' : told.value), from: '' } : null;
}
function choicesFree(f) {
  const m = enginePairs(S[f.from]);
  delete m[f.name];
  S[f.from] = Object.entries(m).map(([a, b]) => a + '=' + b).join(';');
  changed();
}

// More than the 2x AMD FSR can make is asked of it, as the program saw (launcher.ps1, Get-Warnings).
const choicesFramesCut = () => !['off', '2x'].includes(S.FrameGen) && !!facts && (facts.warnings || []).some(w => /^Frame generation: AMD FSR makes 2x/.test(w));
// More than the 3x Apex's can make is asked of it.
const choicesApexCut = () => !['off', '2x'].includes(S.FrameGen) && !!facts && (facts.warnings || []).some(w => /^Frame generation: Apex makes 3x/.test(w));
// Apex's files on this PC are not the version this launcher offers: one it knows by its number, or another.
const anrOther = () => { const a = (facts && facts.anr) || {}; return a.card !== false && a.here && a.here !== a.version ? a : null; };
const anrOtherText = a => a.here === '?'
  ? L(`Citrone is checked with Apex's v${a.version}; the files on this PC are another version.`, `Citrone è controllato con la v${a.version} di Apex; i file su questo PC sono di un'altra versione.`)
  : L(`Apex's v${a.version} is here, checked with Citrone. This PC has v${a.here}.`, `C'è la v${a.version} di Apex, controllata con Citrone. Su questo PC c'è la v${a.here}.`);
const anrOtherGet = a => L(`Get v${a.version} (${a.mb || '?'} MB)`, `Scarica la v${a.version} (${a.mb || '?'} MB)`);
// What stands in a choice's way on this PC, with what puts it right: the first that counts, or null.
// { level: warn | note, text, acts: [{ id, label, click }], busy }
function choicesTrouble(k) {
  const pc = (init && init.pc) || {}, mb = Number(pc.cardMB) || 0, ffx = facts && facts.ffx, set = (id, label, key, v) => ({ id, label, click: () => setChoice(key, v) });
  const files = () => {
    if (!ffx || (ffx.path && ffx.level === 'ok')) return null;
    if (ffxGet && ffxGet.busy) return { busy: true, text: cap(ffxGet.text || '') };
    const get = { id: 'ffx', label: ffx.path ? 'Get them again' : L(`Get them (${facts.ffxMB || 9} MB)`, `Scaricali (${facts.ffxMB || 9} MB)`), click: () => getFfx(false) };
    if (ffxGet && ffxGet.level === 'bad') return { level: 'warn', text: ffxGet.text, acts: [get] };
    return ffx.path ? { level: 'warn', text: ffx.text, acts: [get] } : { level: 'warn', text: "AMD's files are not on this PC, so the game's own upscaler draws the picture.", acts: [get] };
  };
  const noUpscaling = S.Fsr === 'off';
  switch (k) {
    case 'Fsr': return noUpscaling || dlssUsed() ? null : files();
    case 'Dlss': {
      const d = (facts && facts.dlss) || {};
      if (!nvidiaCard() || S.Dlss === 'off' || noUpscaling) return null;
      if (dlssUsed()) return null;
      if (S.FrameGen !== 'off') return { level: 'note', text: 'With frame generation on, AMD FSR does the upscaling.' };
      if (!facts || d.path) return null;
      if (dlssGet && dlssGet.busy) return { busy: true, text: dlssGet.text };
      return { level: 'warn', text: dlssGet && dlssGet.level === 'bad' ? dlssGet.text : "NVIDIA's file is not on this PC: AMD FSR does the upscaling.", acts: [{ id: 'dlss', label: L(`Get it (${d.mb || '?'} MB)`, `Scaricalo (${d.mb || '?'} MB)`), click: () => getDlss(false) }] };
    }
    case 'FrameGen': {
      if (S.FrameGen === 'off') return null;
      // Quality is the size the game's own upscaler draws at: the least there is to notice.
      if (noUpscaling) return { level: 'warn', text: 'It needs Upscaling on: as it is, no frames are added.', acts: [set('upscaling', 'Turn upscaling on', 'Fsr', 'quality')] };
      const f = files();
      if (f) return f.busy ? f : Object.assign(f, ffx.path || (ffxGet && ffxGet.level === 'bad') ? {} : { text: "It needs AMD's files, and they are not on this PC: as it is, no frames are added." });
      if (choicesFramesCut()) return { level: 'note', text: 'AMD FSR makes 2x at most: it runs as 2x.', acts: [set('frames', 'Use 2x', 'FrameGen', '2x')] };
      if (choicesApexCut()) return { level: 'note', text: 'Apex makes 3x at most: it runs as 3x.', acts: [set('frames', 'Use 3x', 'FrameGen', '3x')] };
      return pc.vendor === 0x1002 ? { level: 'note', text: 'Turn AFMF off in AMD Software: the two do not work together.' } : null;
    }
    case 'Anr': {
      const a = (facts && facts.anr) || {};
      if (S.Anr !== 'on' || !facts) return null;
      if (a.card === false) return { level: 'warn', text: 'Not for this card: a GeForce GTX 16 or RTX, a Radeon RX 5000 or newer (integrated ones too), or an Intel Arc or Core Ultra.', acts: [set('anr-off', 'Turn it off here', 'Anr', 'off')] };
      if (anrGet && anrGet.busy) return { busy: true, text: anrGet.text };
      if (!a.path) return { level: 'warn', text: anrGet && anrGet.level === 'bad' ? anrGet.text : "Apex's files are not on this PC: as it is, it does nothing.", acts: [{ id: 'anr', label: L(`Get it from Apex (${a.mb || '?'} MB)`, `Scaricala da Apex (${a.mb || '?'} MB)`), click: () => getAnr() }] };
      if (S.FrameGen === 'off') return { level: 'warn', text: 'It needs frame generation on: as it is, no frames are added.', acts: [set('anr-frames', 'Turn frame generation on', 'FrameGen', '2x')] };
      if (anrOther()) return { level: 'note', text: anrGet && anrGet.level === 'bad' ? anrGet.text : anrOtherText(a), acts: [{ id: 'anr', label: anrOtherGet(a), click: () => getAnr() }] };
      return { level: 'note', text: 'A beta, tried in play on a GeForce RTX 3060 only. Best at 2x, from 30 fps of its own up.' };
    }
    case 'AntiLag': return S.AntiLag === 'on' && S.FrameGen !== 'off' ? { level: 'warn', text: 'It waits while frame generation runs.', acts: [set('framegen', 'Turn frame generation off', 'FrameGen', 'off')] } : null;
    case 'Sharpening': return S.Sharpening !== 'off' && noUpscaling ? { level: 'warn', text: 'It works on an upscaled picture only, and Upscaling is off.', acts: [set('upscaling', 'Turn upscaling on', 'Fsr', 'quality')] } : null;
    case 'Hdr': return S.Hdr === 'on' && pc.hdr === false ? { level: 'warn', text: "Windows has HDR off on this screen. Turn it on in Windows' display settings, or the game stays without.", acts: [set('hdr', 'Turn it off here', 'Hdr', 'off')] } : null;
    case 'Output': case 'Console':
      if (S.Console === 'series-s' && !['', 'title', '1920x1080', '1664x936', '1280x720'].includes(outputSize())) {
        return { level: 'warn', text: k === 'Output' ? 'World detail Lower keeps memory for 1920x1080 or less.' : 'Lower keeps memory for 1920x1080 or less, and the resolution is above it.', acts: [set('size', 'Use 1920x1080', 'Output', '1920x1080')] };
      }
      return k === 'Console' && S.Console === 'series-x' && mb && mb < 11.5 * 1024 ? { level: 'warn', text: L(`High is made for cards with 14 GB, and this one has ${Math.round(mb / 1024)}.`, `Alto è fatto per schede con 14 GB, e questa ne ha ${Math.round(mb / 1024)}.`), acts: [set('world', 'Use Lower', 'Console', 'series-s')] } : null;
    case 'TextureDetail': return S.TextureDetail === 'full' && mb && mb < 9.5 * 1024 && !(cardMemory && cardMemory.peakMb > 0) && !(choicesSide() && (choicesFit() || {}).k === k)
      ? { level: 'note', text: L(`Whole textures can fill a card with ${Math.round(mb / 1024)} GB.`, `Le texture intere possono riempire una scheda con ${Math.round(mb / 1024)} GB.`), acts: [set('textures', 'One level lower', 'TextureDetail', '1')] } : null;
    case 'FrameRate': {
      const hz = pc.display && Math.round(pc.display.hz), n = Number(S.FrameRate);
      if (!(hz > 0) || !(n > hz + 1)) return null;
      const fit = offered('FrameRate').map(o => Number(o[0])).filter(x => x > 0 && x <= hz + 1).pop();
      return { level: 'note', text: L(`This screen shows ${hz} a second at most.`, `Questo schermo ne mostra al massimo ${hz} al secondo.`), acts: fit ? [set('rate', L(`Use ${fit}`, `Usa ${fit}`), 'FrameRate', String(fit))] : [] };
    }
    case 'EmptyLists': return S.EmptyLists === 'send' ? { level: 'note', text: 'About 6% slower on average.', acts: [set('skip', 'Leave them out', 'EmptyLists', 'skip')] } : null;
    default: return null;
  }
}
function choicesLine(level, key, text, acts, more) {
  return h('div', { class: 'choices-say ' + level, id: 'choices-say-' + key }, h('span', { class: 'dot' }), h('span', { class: 'choices-text selectable' }, text),
    (acts || []).map(a => h('button', { class: 'ghost small', id: `choices-${key}-${a.id}`, disabled: !!a.off, title: a.title || null, onclick: a.click }, a.label)), more || null);
}
// Under a row: who decides instead of it, what stands in its way, what was done to it inside the game.
function choicesSays(k) {
  const id = k.replace(/[^A-Za-z0-9]/g, '-'), f = choicesForced(k);
  if (f) {
    const by = f.from === 'LabEngine' ? L('A Lab test decides this', 'Lo decide una prova del Lab') : f.from ? L('The extra settings decide this', 'Lo decidono le impostazioni extra') : L('Decided outside the launcher', 'Deciso fuori dal launcher');
    return [choicesLine('warn', id, [by + ': ', h('span', { class: 'choices-mono' }, f.name + (f.value === '' ? '' : '=' + f.value)), '.'], f.from ? [{ id: 'free', label: 'Let this row decide', click: () => choicesFree(f) }] : [])];
  }
  const t = choicesTrouble(k), out = [];
  if (t && t.busy) out.push(h('div', { class: 'choices-say busy', id: 'choices-say-' + id }, slice(20), h('span', { class: 'choices-text' }, t.text)));
  else if (t) out.push(choicesLine(t.level, id, t.text, t.acts));
  const d = takenNow().find(x => x.k === k);
  if (d) out.push(choicesTaken(d, id));
  return out;
}

// ---------------------------------------------------------------------------------------------
// What was changed in the game: it is a choice here by now (taken.js), said under its row until it is put
// away; the ones with no row here stay in the game's own files.
function choicesTaken(d, id) {
  const now = takenShown(d, 'now'), was = takenShown(d, 'was');
  return choicesLine('news', id + '-f10', [L('Changed in the game: ', 'Cambiata in gioco: '), h('b', null, now), '.', was && was !== now ? L(` It was ${was}.`, ` Era ${was}.`) : ''], [{ id: 'back', label: 'Put it back', click: () => takenUndo([d]) }],
    h('button', { class: 'x', id: `choices-${id}-let`, 'aria-label': 'Fine as it is', title: 'Fine as it is', onclick: () => takenAway([d]) }, '\u2715'));
}
const CHOICES_F10_NAMES = { frame_generator: 'Frame generator', reflex: 'NVIDIA Reflex', first_person: 'First-person view', card_budget: 'Card memory limit', skip_movies: 'Intro videos', gamma: 'Gamma' };
// The last match's drawer: all that was changed in it.
function choicesMatchPart() {
  const list = last && !last.preload && last.report && Array.isArray(last.report.f10) ? last.report.f10.filter(c => c && c.name) : [];
  if (!list.length) return null;
  choicesAsk();
  const back = takenNow(), row1 = k => (carePic(k) ? picRow(k) : null), name = c => (has(TAKEN_ROWS, c.name) ? nameOf(TAKEN_ROWS[c.name][0]) : CHOICES_F10_NAMES[c.name] || (row1(c.name) || {}).label || careName(c.name));
  const said = v => (v === 'default' ? tr("the game's own") : v === 'on' ? tr('On') : v === 'off' ? tr('Off') : String(v));
  return h('div', { class: 'choices-f10', id: 'choices-f10' }, h('h3', null, 'Changed with F10'),
    list.slice(0, 12).map(c => h('div', { class: 'care-change' }, h('b', null, name(c)), c.from ? [h('span', null, said(c.from)), h('i', { 'aria-hidden': 'true' }, '\u2192')] : null, h('span', { class: 'to' }, said(c.to)))),
    list.length > 12 ? h('div', { class: 'note' }, L(`and ${list.length - 12} more`, `e altre ${list.length - 12}`)) : null,
    h('div', { class: 'choices-f10foot' }, h('span', { class: 'note' }, 'The next start has them too.'),
      back.length ? h('button', { class: 'ghost small', id: 'choices-f10-back', onclick: () => takenUndo(back) }, back.length === 1 ? 'Put it back' : 'Put them back') : null));
}
matchBody = (own => () => {
  const parts = own(), mine = choicesMatchPart();
  if (mine && Array.isArray(parts)) parts.splice(parts.length - 1, 0, mine);
  return parts;
})(matchBody);

// ---------------------------------------------------------------------------------------------
// The card's memory: what the last match took, whether today's choices take more or less, and the least to
// lower when it does not fit. Only what was measured has a number.
function choicesDrawn(o, f) {
  const at = o === 'title' ? '3840x2160' : o === 'screen' ? (offered('Output').find(x => x[0] === 'screen') || ['', ''])[1] : o, m = /(\d+)x(\d+)/.exec(at || '');
  const mode = f === 'auto' ? (facts && facts.ffx && (facts.ffx.path || dlssUsed()) ? 'performance' : 'off') : f;
  return [m ? m[1] * m[2] : 0, mode === 'off' ? 0.67 : FSR_SCALE[mode] || 1];
}
// { less: [keys], more: [keys] }: the choices away from the ones the last match was measured with.
function choicesSince() {
  const c = cardMemory, s = (c && c.settings) || {}, out = { less: [], more: [] };
  const was = k => (s[k] == null ? null : String(s[k]).toLowerCase()), add = (k, a, b) => { if (a !== b) out[b < a ? 'less' : 'more'].push(k); };
  const o = was('Resolution'), f = was('Upscaler'), t = was('TextureDetail');
  if (o != null) add('Output', choicesDrawn(o, 'native')[0], choicesDrawn(S.Output, 'native')[0]);
  if (f != null) add('Fsr', choicesDrawn('title', f)[1], choicesDrawn('title', S.Fsr)[1]);
  const steps = ['2', '1', 'full'];
  if (t != null && steps.includes(t)) add('TextureDetail', steps.indexOf(t), steps.indexOf(S.TextureDetail));
  return out;
}
const choicesTotal = () => (cardMemory && cardMemory.budgetMb > 0 ? cardMemory.budgetMb : Number(init && init.pc && init.pc.cardMB) || 0);
// The one thing to lower first, or null when nothing says that it does not fit.
function choicesFit() {
  const total = choicesTotal(), mb = Number(init && init.pc && init.pc.cardMB) || 0;
  if (!total) return null;
  const world = careDown('Console', ['series-x', 'series-s']), textures = careDown('TextureDetail', ['full', '1', '2']), step = careLower(mb);
  const since = choicesSince(), out = careMemory();
  if (since.less.length && !since.more.length) return null;
  if (out && out.card && !careMemoryDone()) return step ? Object.assign({ out: true }, step) : null;
  if (cardMemory && cardMemory.peakMb > 0) return cardMemory.peakMb >= total * .94 && step ? step : null;
  // Never measured here: only what the presets know of a card this size.
  return (mb < 11.5 * 1024 && world) || (mb < 9.5 * 1024 && S.TextureDetail === 'full' && textures) || null;
}
const choicesNames = l => l.map(k => tr(nameOf(k))).join(L(' and ', ' e '));
function choicesMemory() {
  const c = cardMemory, total = choicesTotal(), used = c && c.peakMb > 0 ? c.peakMb : 0, fit = run ? null : choicesFit();
  if (!total || (!used && !fit && !(init && has(init, 'cardMemory')))) return null;
  const s = choicesSince(), since = s.less.length && s.more.length ? L('Changed since: the next match measures it again.', 'Cambiata da allora: la prossima partita la misura di nuovo.')
    : s.less.length ? L(`Less now: you lowered ${choicesNames(s.less)}.`, `Ora di meno: hai abbassato ${choicesNames(s.less)}.`) : s.more.length ? L(`More now: you raised ${choicesNames(s.more)}.`, `Ora di più: hai alzato ${choicesNames(s.more)}.`) : null;
  return h('div', { class: 'choices-memory' + (fit ? ' tight' : ''), id: 'choices-memory' },
    h('button', { class: 'choices-gauge', id: 'choices-loads', 'aria-expanded': String(choicesLoads), title: 'What weighs on it', onclick: () => { choicesLoads = !choicesLoads; choicesAt = ''; render(); } },
      slice(52, used ? Math.min(100, 100 * used / total) : 0),
      h('span', { class: 't' }, h('span', { class: 'k' }, 'Video memory'), h('b', null, used ? L(`${gb1(used)} of ${gb1(total)} GB`, `${gb1(used)} di ${gb1(total)} GB`) : `${Math.round(total / 1024)} GB`),
        h('span', null, since || (used ? 'The most the last match took.' : 'The next match says how much it takes.')))),
    fit ? h('div', { class: 'choices-fit' }, h('span', null, fit.out ? 'It ran out in the last match.' : used ? 'Nearly full: past it the game slows down.' : 'These settings are made for a bigger card.'),
      h('button', { class: 'ghost small', id: 'choices-fit', disabled: !!presetBusy, onclick: () => setChoice(fit.k, fit.to) }, 'Make it fit'),
      h('span', { class: 'note' }, tr(nameOf(fit.k)) + ': ' + choicesBare(presetShown(fit.k, fit.from)) + ' \u2192 ' + choicesBare(presetShown(fit.k, fit.to)))) : null);
}
const CHOICES_LOADS = ['Console', 'TextureDetail', 'Output', 'Fsr', 'FrameGen', '#distance'];
function choicesLoadsBody() {
  return [h('h2', null, 'What weighs on it'), h('p', { class: 'choices-lead' }, 'The more of these, the more memory the game takes. How much each one takes was not measured, so there is no number beside it.'),
    h('div', { class: 'choices-gets' }, CHOICES_LOADS.filter(rowShown).map(k => h('button', { class: 'choices-get', onclick: () => choicesGo(k) }, h('span', { class: 't' }, h('b', null, CHOICES_NAMES[k] || nameOf(k)), h('span', null, choicesValue(k)))))),
    h('button', { class: 'more', id: 'choices-loads-back', style: 'margin:0;align-self:flex-start', onclick: () => { choicesLoads = false; render(); } }, 'Back')];
}

// ---------------------------------------------------------------------------------------------
// What the next start does with these choices on this card: on, off, or held back and by what. The
// program's word (`facts.effective`) goes first; without it, only what the page knows for certain.
function choicesGets() {
  if (!facts) return [];
  const pc = (init && init.pc) || {}, out = [], told = (choicesFresh() && facts.effective) || {};
  const add = (k, name, state, text) => { const t = told[k]; out.push(t && t.state && t.state !== state ? { k, name, state: t.state, text: t.why ? tr(t.why) : '' } : { k, name, state, text }); };
  const late = k => { const t = choicesTrouble(k); return t && (t.busy || t.level === 'warn') ? t.text : ''; };
  const up = S.Fsr === 'off' ? '' : late('Fsr');
  add('Fsr', dlssUsed() ? 'NVIDIA DLSS' : 'AMD FSR', up ? 'blocked' : S.Fsr === 'off' ? 'off' : 'on', up || renderSize());
  add('FrameGen', 'Frame generation', S.FrameGen === 'off' ? 'off' : late('FrameGen') ? 'blocked' : 'on', S.FrameGen === 'off' ? '' : late('FrameGen') || (choicesFramesCut() ? 'AMD FSR makes 2x at most: it runs as 2x.' : choicesApexCut() ? 'Apex makes 3x at most: it runs as 3x.' : '') || L(`${S.FrameGen}: more frames shown, a little more delay.`, `${S.FrameGen}: più frame mostrati, un po' più di ritardo.`));
  if (rowShown('AntiLag')) add('AntiLag', 'AMD Anti-Lag 2', S.AntiLag === 'off' ? 'off' : late('AntiLag') ? 'blocked' : 'on', late('AntiLag'));
  add('Hdr', 'HDR', S.Hdr === 'off' ? 'off' : late('Hdr') ? 'blocked' : 'on', S.Hdr === 'off' ? '' : late('Hdr') ? 'Windows has HDR off on this screen.' : pc.nits > 0 ? L(`Up to ${pc.nits} nits, from the screen.`, `Fino a ${pc.nits} nit, dallo schermo.`) : '');
  if (pc.rt === false) out.push({ k: 'NoRayTracing', name: 'Ray tracing', state: 'blocked', text: 'This card has none.' });
  for (const k of Object.keys(told)) if (told[k] && told[k].state === 'blocked' && has(SPEC.options, k) && rowShown(k) && S[k] !== offered(k)[0][0] && !out.some(x => x.k === k)) add(k, nameOf(k), '', '');
  // What a row above it decides for good is no surprise there: forced ones say by whom.
  for (const x of out) { const f = choicesForced(x.k); if (f && !told[x.k]) { x.state = 'forced'; x.text = f.name + '=' + f.value; } }
  return out;
}
const CHOICES_STATE = { on: 'On', off: 'Off', blocked: 'Held back', forced: 'Decided elsewhere' };
function choicesGetsBody() {
  const list = choicesGets();
  return [h('h2', null, 'What you get'), h('p', { class: 'choices-lead' }, run ? 'From the next start, with these settings on this PC.' : 'At the next start, with these settings on this PC.'),
    list.length ? h('div', { class: 'choices-gets' }, list.map(x => h('button', { class: 'choices-get ' + x.state, onclick: () => choicesGo(x.k), 'aria-label': tr(x.name) + ': ' + tr(CHOICES_STATE[x.state]) },
      h('span', { class: 'choices-mark', 'aria-hidden': 'true' }, x.state === 'on' ? icon('check') : x.state === 'off' ? '\u2013' : '!'),
      h('span', { class: 't' }, h('b', null, x.name), x.text ? h('span', null, x.text) : null)))) : h('div', { class: 'waitline' }, slice(24), h('span', null, 'Looking at this PC'))];
}

// ---------------------------------------------------------------------------------------------
// The explanation of one row, large, at the right.
function choicesHelp(k, plainEnglish) {
  const t = String(SPEC.help[k] || '').replace(/\s*\((?:HLE_|--)[^()]*\)/g, '').split(/(?<=\.)\s+/).filter(s => !/HLE_/.test(s)).join(' ');
  if (plainEnglish || LANG !== 'it') return t;
  const it = tr(t);
  return it !== t ? it : noteOf(k);
}
const choicesTold = id => /^(#pic:|lab:|eng:|#distance$)/.test(id) || has(SPEC.options, id);
// What the engine gets for it.
function choicesValue(k) {
  if (k === '#distance') return presetNow('distance') || '';
  if (k.startsWith('#pic:')) { const v = presetNow(k.slice(1)); return pic && pic.values && pic.values[k.slice(5)] && pic.values[k.slice(5)] !== 'default' ? pic.values[k.slice(5)] : ownValue(pic, k.slice(5)) || (/density/.test(k) ? v : tr("The game's own")); }
  const f = choicesForced(k);
  if (f) return f.value === '' ? f.name : f.value;
  const o = offered(k).find(x => x[0] === S[k]), live = o && o === offered(k)[0] ? liveValue(k) : '';
  return live ? cap(tr(live)) : o ? choicesBare(cap(tr(o[1]))) : S[k];
}
function choicesAbout(id) {
  const fact = (a, b) => (b ? h('div', { class: 'choices-fact' }, h('span', { class: 'k' }, a), h('span', { class: 'selectable' }, b)) : null), more = (a, b) => (b ? h('p', null, h('b', null, a), ' ', b) : null);
  const page1 = (name, value, state, text, extra, facts1, key) => [h('h2', null, name), h('div', { class: 'choices-now' }, h('span', { class: 'k' }, run ? 'From the next start' : 'The engine gets'), h('b', null, value)),
    state ? h('div', { class: 'choices-state ' + state.state }, h('span', { class: 'choices-mark' }, state.state === 'on' ? icon('check') : state.state === 'off' ? '\u2013' : '!'), h('span', null, state.text)) : null,
    h('p', { class: 'choices-lead selectable' }, text), extra, facts1, key ? h('div', { class: 'choices-mono selectable choices-key' }, key) : null];
  if (id.startsWith('eng:')) {
    const e = engineEntry(id.slice(4));
    if (!e) return null;
    const v = engineOn(e), i = e.values.indexOf(v), fit = engineFit(e, v);
    return page1(e.label, v ? tr((e.labels || [])[i] || v) : tr(e.release || 'Release') + ' (' + tr('release') + ')', fit.state === 'ok' ? { state: 'on', text: tr('Fits this PC') } : null, e.about,
      [more('What to look for in game:', e.look), more('What it needs:', L(...fitNeeds(fitEntry(e)))), e.cost ? h('p', { class: 'choices-cost' }, e.cost) : null, more('Tried here:', e.tried)], null, e.key + (v ? '=' + v : ''));
  }
  if (id.startsWith('lab:')) {
    const x = (LAB || []).find(y => y.key === id.slice(4));
    if (!x) return null;
    const v = labValue(x.key), own = ownValue(lab, x.key);
    return page1(x.label, v !== 'default' ? v : own || tr("The game's own"), null, x.about, more('Tried here:', TRIED && TRIED[x.key]),
      [fact("The game's own", own), fact('When', x.live ? 'At once in the game too' : 'From the next start')], x.key);
  }
  if (id.startsWith('#pic:')) {
    const key = id.slice(5), r = picRow(key);
    if (!r) return null;
    return page1(r.label, choicesValue(id), null, r.about, null, [fact("The game's own", ownValue(pic, key)), fact('F10', PIC_LIVE.includes(key) ? 'Changes at once in the game too' : 'In the game it makes its shaders again: a pause of a few seconds')], key);
  }
  if (id === '#distance') return page1('Detail distance', choicesValue(id), null, 'How far out objects and grass keep their detail. At 0.5 it comes in to half. Less is less work for the card and the processor; some vehicles and the insides of buildings show up from closer too.', null, fact("The game's own", '1'), DIST_KEYS.join(', '));
  const first = offered(id)[0], s = choicesGets().find(x => x.k === id), name = choicesEngineName(id);
  return page1(nameOf(id), choicesValue(id), s && s.state !== 'forced' && s.text && !choicesTrouble(id) ? s : null, choicesHelp(id), null,
    [fact('Default', choicesBare(optLabel(id, first, true))), fact('F10', inF10(id) ? 'In the game too: a change made there is kept here' : ''), locks.has(id) ? fact('Locked', 'Presets leave it as it is') : null], name);
}
function choicesPaneBody() {
  const about = choicesAt && choicesTold(choicesAt) ? choicesAbout(choicesAt) : null;
  return about || (choicesLoads ? choicesLoadsBody() : page === 'lab' && !choicesFinding()
    ? [h('h2', null, 'One at a time'), h('p', { class: 'choices-lead' }, 'Change one test, play, close the game: the report says what it did. Stop on a test to read what it does and what to look for.')] : choicesGetsBody());
}
function choicesPane() {
  const mem1 = page === 'lab' && !choicesFinding() ? null : choicesMemory();
  return h('aside', { class: 'choices-pane', id: 'choices-pane', 'aria-live': 'polite' }, h('div', { class: 'choices-panebody', id: 'choices-panebody', 'data-scroll': 'choices-pane' }, choicesPaneBody()), mem1);
}
function choicesShow(id) {
  if (id === choicesAt) return;
  choicesAt = id;
  const b = document.getElementById('choices-panebody');
  if (!b) return;
  b.replaceChildren(...[choicesPaneBody()].flat(4).filter(x => x != null && x !== false));
  b.scrollTop = 0;
}
// It follows the pointer once it rests on a row, and the keyboard or a controller at once; on the way to
// the pane itself it stays as it is.
let choicesRest = 0;
document.addEventListener('pointerover', e => {
  if (!choicesSide() || padOn) return;
  clearTimeout(choicesRest);
  if (e.target.closest('.choices-pane')) return;
  const r = e.target.closest('.choices-split [data-choice]');
  if (r && choicesTold(r.dataset.choice)) choicesRest = setTimeout(() => choicesShow(r.dataset.choice), 110);
  else if (!e.target.closest('.choices-split .card')) choicesRest = setTimeout(() => { if (!document.querySelector('.choices-split [data-choice] :focus-visible')) choicesShow(''); }, 700);
}, { passive: true });
document.addEventListener('focusin', e => {
  const r = e.target.closest && e.target.closest('.choices-split [data-choice]');
  if (r && choicesTold(r.dataset.choice) && e.target.matches(':focus-visible')) { clearTimeout(choicesRest); choicesShow(r.dataset.choice); }
});

// ---------------------------------------------------------------------------------------------
// The rows, as the page draws them, with what this file adds.
function choicesDress(node, id) {
  if (!(node instanceof Element)) return node;
  node.dataset.choice = id;
  const side = choicesSide() && choicesTold(id), name = node.querySelector('.name'), note = name && name.nextElementSibling;
  if (side) {
    // Told at the right: here a row is its name and its choice.
    for (const e of [note, /^(#pic:|lab:)/.test(id) && note && note.nextElementSibling]) if (e && e.classList.contains('note') && !e.style.color && !e.id) e.classList.add('choices-told');
    for (const e of node.querySelectorAll('.what>.full,.what>.fit-more')) e.classList.add('choices-told');
  }
  if (name && choicesNew.has(id)) { name.append(h('span', { class: 'tag choices-new' }, 'New')); node.classList.add('is-new'); }
  if (has(SPEC.options, id)) {
    if (choicesForced(id)) { node.classList.add('choices-forced'); for (const e of node.querySelectorAll('.ctl button:not(.lockbtn),.ctl select')) e.disabled = true; }
    node.append(...choicesSays(id));
  }
  if (id === '#render' && !choicesSide()) node.append(h('button', { class: 'ghost small', id: 'choices-render-all', onclick: () => dialog({ title: 'What you get', body: () => h('div', { class: 'choices-panebody inbox' }, choicesGetsBody().slice(1), choicesMemory()) }) }, 'All of it'));
  return node;
}
row = (own => (k, advanced) => { const n = own(k, advanced); return Array.isArray(n) ? n : choicesDress(n, k); })(row);
labRowNode = (own => x => choicesDress(own(x), 'lab:' + x.key))(labRowNode);
renderEngineTests = (own => (q, only) => {
  const box = own(q, only);
  if (box) for (const c of box.querySelectorAll('select[id^="lab-engine-"]')) {
    const e = engineEntry(c.id.slice(11)), r = c.closest('.row');
    if (!e || !r) continue;
    choicesDress(r, 'eng:' + e.key);
    if (choicesSide()) for (const n of r.querySelectorAll('.what>.note')) if (!n.id && !(n.style.color && engineInMore(e.key) != null && n === n.parentElement.lastElementChild)) n.classList.add('choices-told');
    const v = engineOn(e), fit = engineFit(e, v), gone = engineGone(e), acts = [];
    if (fit.state === 'no' && engineValue(e.key)) acts.push({ id: 'off', label: 'Turn it off', click: () => engineSet(e.key, '') });
    else for (const [k, want] of gone.slice(0, 2)) { const o = engineEntry(k); if (o && !run) acts.push({ id: 'with-' + k, label: gone.length > 1 ? L(`Turn on \u201c${tr(o.label)}\u201d`, `Accendi \u00ab${tr(o.label)}\u00bb`) : 'Turn that on too', click: () => engineAsk(o, want || o.values.find(x => x !== '0') || o.values[0]) }); }
    if (acts.length) r.append(h('div', { class: 'choices-acts' }, acts.map(a => h('button', { class: 'ghost small', id: `choices-${e.key}-${a.id}`, disabled: !!run, onclick: a.click }, a.label))));
  }
  return box;
})(renderEngineTests);
function choicesEngineRow(e) {
  const box = renderEngineTests(e.key.toLowerCase(), false), c = box && box.querySelector('#lab-engine-' + e.key);
  return c ? c.closest('.row') : null;
}
// Said under the row now, with its button.
rowWarnings = () => null;
coresNote = (own => () => (choicesForced('Cores') ? null : own()))(coresNote);
// With the default told at the right, a choice is only its own name here.
optLabel = (own => (k, o, plain1) => (choicesSide() && !plain1 ? choicesBare(own(k, o, true)) : own(k, o, plain1)))(optLabel);
function choicesSegMost() { return choicesSide() ? (CHOICES_WIDE.matches && window.innerWidth >= 1300 ? 44 : 32) : 56; }

// ---------------------------------------------------------------------------------------------
// The page round the rows: the search, how many were changed, and the rest behind three dots.
function choicesCount(p) { return choicesItems().filter(it => it.page === p && it.changed()).length; }
navCount = (own => p => (init && !init.setup && (p === 'lab' || (has(TABS, p) && TABS[p].groups)) ? choicesCount(p) : own(p)))(navCount);
tabFrame = (own => (p, extra, body, search) => {
  if (!search) return own(p, extra, body, search);
  const found = choicesFinding() ? choicesFound() : null, items = extra ? (extra.matches('button') ? [extra] : [...extra.querySelectorAll('button')]) : [];
  const n = choicesItems().filter(it => it.changed()).length;
  if (choicesOwn) items.push(h('button', { id: 'choices-own', onclick: choicesOwnOpen }, 'Your presets\u2026'));
  for (const b of items) { b.className = 'choices-item' + (b.classList.contains('on') ? ' on' : ''); b.addEventListener('click', () => { choicesMenu = false; const m = document.getElementById('choices-menu'); if (m) m.remove(); }, true); }
  const tools = h('div', { class: 'choices-tools' },
    n || choicesOnly ? h('button', { class: 'choices-only', id: 'choices-only', 'aria-pressed': String(choicesOnly), title: choicesOnly ? 'Back to the page' : 'Only what you changed, on every page', onclick: () => { choicesOnly = !choicesOnly; choicesMost = 0; choicesAt = ''; render(); const s = document.querySelector('#main .scroll'); if (s) s.scrollTop = 0; } }, L('Changed', 'Cambiate'), h('span', { class: 'n' }, String(n))) : null,
    items.length ? h('div', { class: 'choices-dots' }, h('button', { class: 'choices-dot3', id: 'choices-dots', 'aria-label': 'More', 'aria-expanded': String(choicesMenu), title: 'More', onclick: () => { choicesMenu = !choicesMenu; render(); if (choicesMenu) { const f = document.querySelector('#choices-menu button:not([disabled])'); if (f && (padOn || document.body.classList.contains('keys'))) f.focus(); } } }, h('i'), h('i'), h('i')),
      choicesMenu ? h('div', { class: 'choices-menu', id: 'choices-menu' }, items) : null) : null);
  const f = own(p, tools, found ? found.scroll : body, search), box = f.querySelector('.search'), input = box && box.querySelector('input');
  if (found) {
    f.querySelector('h1').textContent = query.trim().length > 1 ? L('Search', 'Cerca') : L('Changed', 'Cambiate');
    f.querySelector('.desc').textContent = query.trim().length > 1 ? (found.n ? L(`${found.n} found, on every page.`, found.n === 1 ? '1 trovata, in tutte le pagine.' : `${found.n} trovate, in tutte le pagine.`) : L('On every page.', 'In tutte le pagine.'))
      : found.n === 1 ? L('One setting away from how it comes.', 'Una impostazione diversa da come arriva.') : L(`${found.n} settings away from how they come.`, `${found.n} impostazioni diverse da come arrivano.`);
  }
  if (input) {
    input.value = query;
    input.addEventListener('input', () => { choicesMost = 0; }, true);
    if (query) box.append(h('button', { class: 'x', id: 'choices-clear', 'aria-label': 'Clear the search', onclick: () => { query = ''; render(); const i = document.getElementById('search-' + page); if (i) i.focus(); } }, '\u2715'));
  }
  return f;
})(tabFrame);
renderTab = (own => p => {
  if (choicesPlace !== p) { choicesPlace = p; choicesOnly = false; choicesMenu = false; choicesAt = ''; choicesLoads = false; choicesMost = 0; }
  // One letter is not looked for yet: the page stays whole.
  const kept = query;
  if (query && !choicesFinding()) query = '';
  let f;
  try { f = own(p); } finally { query = kept; }
  const input = f.querySelector('.search input'), only = f.querySelector('#lab-only-changed');
  if (input) input.value = query;
  if (only) only.remove();
  if (choicesSide()) {
    const s = f.querySelector('.scroll');
    if (s) {
      const split = h('div', { class: 'choices-split' });
      s.replaceWith(split);
      split.append(s, choicesPane());
      if (!choicesFinding()) { const r = s.querySelector('[data-choice="#render"]'); if (r) r.remove(); }
    }
  }
  if (['graphics', 'game'].includes(p) && !choicesFinding()) {
    const mine = takenNow().filter(d => has(SPEC.options, d.k)), s = f.querySelector('.scroll');
    if (mine.length > 1 && s) s.prepend(h('div', { class: 'choices-back', id: 'choices-back' }, h('span', null, L(`You changed ${choicesNames(mine.map(d => d.k))} in the game. The next start has them too.`, `In gioco hai cambiato ${choicesNames(mine.map(d => d.k))}. Valgono anche per la prossima partenza.`)),
      h('button', { class: 'ghost small', id: 'choices-back-undo', onclick: () => takenUndo(mine) }, 'Put them back'), h('button', { class: 'x', id: 'choices-back-let', 'aria-label': 'Fine as they are', title: 'Fine as they are', onclick: () => takenAway(mine) }, '\u2715')));
  }
  if (choicesNew.size) setTimeout(choicesWatch, 0);
  return f;
})(renderTab);
go = (own => p => { if (tabOf(p) === page) { query = ''; choicesOnly = false; choicesMenu = false; } own(p); })(go);
padBack = (own => () => {
  if (choicesMenu && !modal && !padPicker) { choicesMenu = false; render(); padFocus(document.getElementById('choices-dots')); return; }
  if (!modal && !padPicker && page !== 'home' && (query || choicesOnly)) { query = ''; choicesOnly = false; render(); return; }
  own();
})(padBack);
document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && !e.altKey && e.key.toLowerCase() === 'f' && init && !init.setup && !modal) {
    e.preventDefault();
    if (!document.getElementById('search-' + page)) go('graphics');
    const i = document.getElementById('search-' + page);
    if (i) { i.focus(); i.select(); }
  }
  if (e.key !== 'Escape' || modal || padPicker || page === 'home') return;
  if (choicesMenu) { choicesMenu = false; render(); const d = document.getElementById('choices-dots'); if (d) d.focus(); } else if (query || choicesOnly) { query = ''; choicesOnly = false; render(); }
});
document.addEventListener('pointerdown', e => { if (choicesMenu && !e.target.closest('.choices-dots')) { choicesMenu = false; const m = document.getElementById('choices-menu'); if (m) m.remove(); const d = document.getElementById('choices-dots'); if (d) d.setAttribute('aria-expanded', 'false'); } });

// ---------------------------------------------------------------------------------------------
// New since the last version: a tag, until it was on the screen for a moment and the page was left.
let choicesNew = new Set();
const choicesSeen = new Set();
let choicesEyes = null;
const choicesAll = () => [...Object.keys(TABS).flatMap(p => (TABS[p].groups || []).flatMap(g => g[1])).filter(k => !k.startsWith('\u00a7')), ...(LAB || []).map(x => 'lab:' + x.key), ...(ENGINE || []).map(e => 'eng:' + e.key)];
function choicesNewLook() {
  let known = null;
  try { known = JSON.parse(store.getItem('hle-known') || 'null'); } catch (e) { known = null; }
  // The first time everything is known: a new copy has nothing new in it.
  if (!Array.isArray(known) || !known.length) { choicesNewKeep(); return; }
  const was = new Set(known);
  choicesNew = new Set(choicesAll().filter(k => !was.has(k)));
}
function choicesNewKeep() { store.setItem('hle-known', JSON.stringify(choicesAll().filter(k => !choicesNew.has(k)))); }
function choicesWatch() {
  if (choicesEyes) choicesEyes.disconnect();
  choicesEyes = new IntersectionObserver(list => {
    for (const x of list) {
      const id = x.target.dataset.choice;
      clearTimeout(x.target.choicesTimer);
      if (x.isIntersecting) x.target.choicesTimer = setTimeout(() => choicesSeen.add(id), 1200);
    }
  }, { threshold: .9 });
  document.querySelectorAll('#main .is-new').forEach(e => choicesEyes.observe(e));
}
pageLeft = (own => (from, to) => {
  if (choicesSeen.size) { for (const id of choicesSeen) choicesNew.delete(id); choicesSeen.clear(); choicesNewKeep(); }
  own(from, to);
})(pageLeft);
renderNav = (own => () => {
  own();
  if (!choicesNew.size) return;
  const pages = new Set(choicesItems().filter(it => choicesNew.has(it.id) && (showAdvanced || it.page !== 'graphics' || !(it.advanced || rowIsAdvanced(it.id)))).map(it => it.page));
  for (const p of pages) { const b = document.getElementById('nav-' + p); if (b && p !== page) { b.append(h('span', { class: 'choices-dotnew', id: 'nav-new-' + p })); b.title = tr('Something new here'); } }
})(renderNav);

// ---------------------------------------------------------------------------------------------
// The player's own presets: kept by the program under a name, shown as what they would change, and passed
// on as a file. Folders, the extra settings and this window's own habits are never part of one.
let choicesOwn = null;       // the last `ownPresets`' items
let choicesOwnAt = '';       // the one open
let choicesOwnName = '';
let choicesOwnKept = '';     // the name being kept: the box is emptied once it is in the list
let choicesOwnSure = '';
let choicesOwnHad = null;    // the names there were when a file was asked for: the new one is then opened
const CHOICES_NEVER = ['Exe', 'Config', 'FidelityFX', 'DataDir', 'More', 'LauncherLanguage', 'AutoBackup', 'Notify', 'CheckUpdates', 'KeepLogs', 'LogFile', 'FrameTimes', 'Build'];
// Whether a value from a file is one this copy offers: anything else in it is left alone.
function choicesValid(k, v) {
  // (Also a value the game's menu has and no list here, as takenIn makes it one. The resolution: this screen's.)
  if (has(SPEC.options, k)) return offered(k).some(o => o[0] === v) || (k !== 'Output' && takenValue(SPEC, k, v) === v);
  if (k === 'WarmPreset') return has(SPEC.warmPresets, v);
  if (v === 'default') return carePic(k) || !!careGame(k);
  const r = carePic(k) ? picRow(k) : careGame(k);
  return !!r && r.values.includes(v);
}
// What a preset would change now, what of it is locked, and what of it is not known here.
function choicesOwnDiff(p) {
  const raw = [], out = { changes: [], locked: [], strange: 0 };
  for (const [k, v0] of Object.entries((p && p.choices) || {})) {
    const v = String(v0 == null ? '' : v0);
    if (CHOICES_NEVER.includes(k)) continue;
    if (k === 'LabEngine') {
      const m = Object.entries(enginePairs(v)).filter(([n, x]) => { const e = engineEntry(n); return e && e.values.includes(x); });
      out.strange += Object.keys(enginePairs(v)).length - m.length;
      raw.push({ key: k, from: S.LabEngine, to: m.map(([a, b]) => a + '=' + b).join(';') });
    } else if (!choicesValid(k, v)) out.strange++;
    else { const now = careValue(k); if (now != null) raw.push({ key: k, from: now, to: v }); }
  }
  for (const c of careSplit(raw)) if (!careSame(c.key, c.from, c.to)) (locks.has(c.key) || locks.has('pic:' + c.key) ? out.locked : out.changes).push(c);
  return out;
}
function choicesOwnUse(p) {
  const d = choicesOwnDiff(p);
  post('by\npreset');
  for (const c of d.changes) if (!(run && careGameKey(c.key))) careSet(c.key, c.to, c.inside);
  presetPicked = '';
  store.removeItem('hle-preset');
  dialog(null);
}
const choicesClean = t => String(t).replace(/[^\p{L}\p{N} _.()+-]/gu, '').replace(/\s+/g, ' ').replace(/^[ .]+/, '').slice(0, 40);
function choicesOwnSave() {
  const name = choicesClean(choicesOwnName).trim().replace(/\.+$/, '');
  if (!name) return;
  choicesOwnAt = choicesOwnKept = name;
  // What waits to be written goes first: the program copies the file.
  keepNow();
  post('ownPresetSave\n' + name);
}
function choicesOwnOpen(name) {
  choicesAsk();
  choicesOwnAt = typeof name === 'string' ? name : '';
  choicesOwnName = choicesOwnSure = '';
  dialog({ title: 'Your presets', body: choicesOwnBody, foot: () => [h('button', { class: 'ghost', id: 'choices-own-import', onclick: () => { choicesOwnHad = (choicesOwn || []).map(p => p.name); post('ownPresetImport'); } }, 'Import a file\u2026')] });
}
function choicesOwnBody() {
  const list = choicesOwn || [], same = () => list.some(p => p.name.toLowerCase() === choicesClean(choicesOwnName).trim().toLowerCase());
  const save = h('button', { class: 'primary', id: 'choices-own-save', disabled: !choicesClean(choicesOwnName).trim(), onclick: choicesOwnSave }, same() ? 'Replace it' : 'Save');
  const input = h('input', { class: 'textin', id: 'choices-own-name', maxlength: '40', placeholder: 'A name for the settings you have now', 'aria-label': 'A name for the settings you have now', value: choicesOwnName, spellcheck: 'false',
    oninput: e => { choicesOwnName = e.target.value; save.disabled = !choicesClean(choicesOwnName).trim(); save.textContent = tr(same() ? 'Replace it' : 'Save'); }, onkeydown: e => { if (e.key === 'Enter') choicesOwnSave(); } });
  return [h('div', { class: 'choices-ownnew' }, input, save),
    !list.length ? h('p', { class: 'lead' }, 'Set things as you like them, give them a name, and they are one click away: one for the evening, one for the shortest wait. A preset can also go to a friend as a file.')
      : h('div', { class: 'choices-ownlist' }, list.map(p => {
        const d = choicesOwnDiff(p), open = choicesOwnAt === p.name, n = d.changes.length, shut1 = !!run && d.changes.some(c => careGameKey(c.key)), id = list.indexOf(p);
        return h('div', { class: 'choices-ownone' + (open ? ' open' : '') },
          h('button', { class: 'choices-ownhead', id: 'choices-own-' + id, 'aria-expanded': String(open), onclick: () => { choicesOwnAt = open ? '' : p.name; choicesOwnSure = ''; render(); } },
            n ? h('span', { class: 'choices-ownmark' }) : h('span', { class: 'tick' }, icon('check')), h('span', { class: 't' }, h('b', null, document.createTextNode(p.name)), h('span', null, [p.when ? careWhen(p.when, true) : '', n ? L(`${n} different from now`, `${n} diverse da ora`) : L('the same as now', 'uguale a ora')].filter(Boolean).join(', '))), chevIcon()),
          open ? h('div', { class: 'choices-ownbody' },
            n ? h('div', { class: 'care-changes' }, d.changes.slice(0, 40).map(careChange), n > 40 ? h('span', null, L(`and ${n - 40} more`, `e altre ${n - 40}`)) : null) : null,
            d.locked.length ? h('div', { class: 'note' }, tr('Locked, not touched') + ': ' + d.locked.map(c => careName(c.key)).join(', ')) : null,
            d.strange ? h('div', { class: 'note' }, d.strange === 1 ? L('One setting in it is not for this PC or this version: left out.', 'Una sua impostazione non è per questo PC o questa versione: lasciata fuori.') : L(`${d.strange} settings in it are not for this PC or this version: left out.`, `${d.strange} sue impostazioni non sono per questo PC o questa versione: lasciate fuori.`)) : null,
            shut1 ? h('div', { class: 'note' }, "The game is open: the ones in the game's own file stay as they are.") : null,
            h('div', { class: 'btnrow' }, n ? h('button', { class: 'primary', id: 'choices-own-use', onclick: () => choicesOwnUse(p) }, 'Use it') : null,
              h('button', { class: 'ghost', id: 'choices-own-export', onclick: () => post('ownPresetExport\n' + p.name) }, 'Save as a file\u2026'),
              h('button', { class: 'ghost', id: 'choices-own-delete', onclick: () => { if (choicesOwnSure === p.name) { choicesOwnSure = ''; choicesOwnAt = ''; post('ownPresetDelete\n' + p.name); } else choicesOwnSure = p.name; render(); } }, choicesOwnSure === p.name ? 'Sure? Press again' : 'Delete'))) : null);
      }))];
}
// Beside the launcher's own, in the quick settings: one line.
presetBlock = (own => () => {
  const parts = own();
  if (choicesOwn && !propOpen && Array.isArray(parts)) parts.splice(2, 0, h('div', { class: 'choices-yours' }, choicesOwn.length ? h('span', { class: 'lbl' }, 'Yours') : null,
    choicesOwn.slice(0, 3).map((p, i) => { const on = !choicesOwnDiff(p).changes.length; return h('button', { class: 'chip', id: 'choices-yours-' + i, 'aria-pressed': String(on), onclick: () => choicesOwnOpen(p.name) }, h('span', { 'data-cut': 'ok' }, document.createTextNode(p.name))); }),
    h('button', { class: 'more', id: 'choices-yours-all', onclick: () => choicesOwnOpen() }, choicesOwn.length > 3 ? L(`All ${choicesOwn.length}`, `Tutti e ${choicesOwn.length}`) : choicesOwn.length ? 'Save another' : 'Save these as your own')));
  return parts;
})(presetBlock);

// The program's messages this file answers (true: mine alone).
function choicesMessage(m) {
  if (m.kind === 'init') {
    choicesOwn = null;
    if (!m.setup) choicesNewLook();
    if (m.repo && !m.setup && !m.shot) setTimeout(() => post('ownPresets'), 0);
    return false;
  }
  if (m.kind === 'facts') choicesLooked = JSON.stringify(S);
  if (m.kind !== 'ownPresets') return false;
  choicesOwn = (Array.isArray(m.items) ? m.items : []).filter(p => p && typeof p.name === 'string' && p.name && p.choices && typeof p.choices === 'object').slice(0, 200);
  if (choicesOwnKept && choicesOwn.some(p => p.name.toLowerCase() === choicesOwnKept.toLowerCase())) choicesOwnName = choicesOwnKept = '';
  if (choicesOwnHad) { const p = choicesOwn.find(x => !choicesOwnHad.includes(x.name)); if (p) { choicesOwnAt = p.name; choicesOwnHad = null; } }
  render();
  return true;
}
