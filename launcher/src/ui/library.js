// The Library page (mods and photos), what to put right on this PC (the System page's first section, and
// its rows among Home's checks), the caches part by part, the question before a start with too little
// room, and the names and zips of the saves (main.rs page() pastes this file into index.html's script).
// Its looks are at the end of citrone.css. Every piece shows only once the program has answered for it.

ICONS.library = '<rect x="3" y="5" width="14" height="12" rx="2"/><path d="M3 14l4-4 4 4 2-2 4 3"/><path d="M20.500 8v10a2 2 0 01-2 2H7"/>';
ICONS.puzzle = '<path d="M9 5a2 2 0 114 0v1h4a1 1 0 011 1v4h-1a2 2 0 100 4h1v4a1 1 0 01-1 1H6a1 1 0 01-1-1v-4h1a2 2 0 100-4H5V7a1 1 0 011-1h3z"/>';
ICONS.pencil = '<path d="M4 20l1-4L16 5l3 3L8 19z"/><path d="M14 7l3 3"/>';
ICONS.down = '<path d="M12 4v11M7 11l5 5 5-5M5 20h14"/>';
SEC.Checks = ['check', 'What to put right first, and what is fine.'];

let libMods = null;       // the last `mods`: { folder, items, drop }
let libPhotos = null;     // the last `photos`' items, newest first
let libFixes = null;      // the last `fixes`' items
let libNoise = null;      // the last `noise`'s items
let libGpu = null;        // the last `gpuChoice`
let libMode = null;       // the last `gameMode`: { on }
let libRoom = null;       // the last `diskRoom`
let libFiles = null;      // the last `titleFiles`
let libFilesBusy = false;
let libFixing = '';       // the fix under way, by its id
let libFineOpen = false;  // the ones already fine, shown
let libModBusy = null;    // { name, on }: a switch asked for and not answered yet
let libPicked = new Set();  // the photos ticked, by id
let libPhotoAll = false;
let libSaving = false;    // photos being saved to Pictures
let libSaved = null;      // the last `photosDone`
let libNaming = null;     // { data, text }: the backup being named
TABS.library.away = true; // no tab until the program answers for mods or photos

const libList = v => (Array.isArray(v) ? v.filter(x => x && typeof x === 'object') : []);
const libWhen = v => (typeof v === 'number' && v > 0 ? dateText(v).replace(/ ·\s*/, ', ') : typeof v === 'string' ? v : '');
function libSize(n) {
  if (!(n >= 0)) return '';
  const u = n >= 1073741824 ? [n / 1073741824, 'GB'] : n >= 1048576 ? [n / 1048576, 'MB'] : [Math.max(n ? 1 : 0, n / 1024), 'KB'];
  const t = u[0] >= 10 || u[1] === 'KB' || !n ? String(Math.round(u[0])) : u[0].toFixed(1);
  return t.replace('.', LANG === 'it' ? ',' : '.') + ' ' + u[1];
}

// ---------------------------------------------------------------------------------------------
// What the program is asked, and what it answers
function libraryAsk(...what) { if (init && init.repo && !init.setup) for (const w of what) post(w); }
function libraryLook() {
  if (libFilesBusy || run) return;
  libFilesBusy = !!libFiles;
  libraryAsk('titleFiles\nlook');
}
function libraryShown(p) {
  if (p === 'library') libraryAsk('mods', 'photos');
  if (p === 'settings') libraryAsk('place');
  if (p === 'system') { libraryAsk('fixes', 'noise', 'gpuChoice', 'gameMode', 'diskRoom'); if (!libFiles) libraryLook(); }
}

// The program's messages this file answers (true: mine alone).
function libraryMessage(m) {
  const mine = () => { if (['library', 'system', 'home'].includes(page)) render(); return true; };
  switch (m.kind) {
    case 'init':
      setTimeout(() => { libraryAsk('fixes', 'noise', 'gpuChoice', 'gameMode', 'diskRoom', 'mods', 'photos'); libraryLook(); }, 0);
      return false;
    case 'ended':
      setTimeout(() => { libraryAsk('noise', 'diskRoom', 'mods', 'photos'); libraryLook(); }, 0);
      return false;
    case 'cachesEmptied':
      libraryAsk('diskRoom');
      return false;
    case 'error':
      if (libFixing || libModBusy || libSaving || libFilesBusy) {
        libFixing = ''; libModBusy = null; libSaving = false; libFilesBusy = false;
        mine();
      }
      return false;
    case 'saves':
      // What a zip brought is among the other saves: in sight, even if that column was put away.
      if (libList(m.others).some(o => o.zip && !(saves && libList(saves.others).some(x => x.data === o.data)))) savesOthersShut = false;
      return false;
    case 'mods':
      libMods = { folder: String(m.folder || ''), items: libList(m.items), drop: !!m.drop };
      libModBusy = null;
      TABS.library.away = false;
      render();
      return true;
    case 'photos': {
      libPhotos = libList(m.items).filter(x => x.id != null).map(x => Object.assign({}, x, { id: String(x.id) })).sort((a, b) => (b.when || 0) - (a.when || 0));
      libPicked = new Set([...libPicked].filter(id => libPhotos.some(x => x.id === id)));
      TABS.library.away = false;
      render();
      return true;
    }
    case 'photosDone':
      libSaving = false;
      libSaved = { count: Number(m.count) || 0, folder: String(m.folder || ''), canOpen: !!m.canOpen };
      libPicked.clear();
      return mine();
    case 'photo': photoCame(String(m.id), m.url); return true;
    case 'fixes': libFixes = libList(m.items); libFixing = ''; if (m.say && m.say.text) carePop(h('span', null, m.say.text), { bad: m.say.level === 'bad', ms: 9000 }); return mine();
    case 'noise': libNoise = libList(m.items); return mine();
    case 'gpuChoice': libGpu = m; return mine();
    case 'gameMode': libMode = m; return mine();
    case 'titleFiles': libFiles = m; libFilesBusy = false; return mine();
    case 'diskRoom':
      libRoom = m;
      if (roomTimer) roomGoOn(); else mine();
      return true;
  }
  return false;
}

// ---------------------------------------------------------------------------------------------
// Before a start: too little room on the disk, or for memory, is said with its numbers, and the
// player decides. Asked of the program again at each Play, for what is free now.
let roomTimer = 0, roomFresh = false, roomSaid = 0;
// "Start anyway" about the disk holds for this start, not for the next ones.
const roomYes = () => Date.now() - roomSaid < 60000;
// "Start anyway" holds for that shortage of memory, whatever its numbers are by then: Home's checks still say
// it, Play asks no more.
const memoryShort = () => (mem && mem.short ? String(mem.short).replace(/\d+([.,]\d+)?/g, '#') : '');
function roomGoOn() {
  clearTimeout(roomTimer);
  roomTimer = 0;
  startPending = false;
  roomFresh = true;
  startClick();
}
function roomShort() { return !!(libRoom && libRoom.enough === false && libRoom.needMb > libRoom.freeMb); }
const roomWords = () => L(`Drive ${libRoom.drive} has ${libSize(libRoom.freeMb * 1048576)} free. This start can need ${libSize(libRoom.needMb * 1048576)} for the shaders it makes.`,
  `Sul disco ${libRoom.drive} ci sono ${libSize(libRoom.freeMb * 1048576)} liberi. Questo avvio può averne bisogno di ${libSize(libRoom.needMb * 1048576)} per gli shader che prepara.`);
// true: nothing to ask, the start goes on.
function libraryRoom() {
  if (libRoom && !roomFresh && !roomYes()) {
    if (startPending || run) return false;
    startPending = true;
    roomTimer = setTimeout(roomGoOn, 1200);
    render();
    libraryAsk('diskRoom');
    return false;
  }
  roomFresh = false;
  const disk = roomShort() && !roomYes(), memory = !!memoryShort() && store.getItem('hle-memory-said') !== memoryShort();
  if (!disk && !memory) return true;
  render();
  const part = (title, text, act, needs) => h('div', { class: 'strip warn' }, h('div', { class: 't' }, h('b', null, title), h('span', { class: 'whole' }, text), needs || null), act ? h('div', { class: 'a' }, act) : null);
  dialog({ title: disk ? 'Not enough room' : 'Memory is short',
    body: () => [
      disk && libRoom ? part(L(`${libSize((libRoom.needMb - libRoom.freeMb) * 1048576)} missing on ${libRoom.drive}`, `Mancano ${libSize((libRoom.needMb - libRoom.freeMb) * 1048576)} su ${libRoom.drive}`), roomWords(),
        statusAct({ label: 'See the caches', id: 'room-caches', onclick: () => closeModal(() => libraryTo('Caches')) })) : null,
      memory && mem ? part('Page file', upper(String(mem.short).replace(/^[^:]+:\s*/, '')), mem.canSet ? statusAct({ label: 'Set it', id: 'room-memory', onclick: () => closeModal(askPageSet) }) : null, mem.canSet ? needTags(true, false) : null) : null,
      h('p', { class: 'lead' }, 'You can start anyway. If it runs out, the game closes by itself; your saves are not touched.')],
    foot: () => [h('button', { class: 'ghost', id: 'room-no', onclick: () => closeModal() }, 'Not now'),
      h('button', { class: 'primary', id: 'room-yes', onclick: () => { if (disk) roomSaid = Date.now(); if (memory) store.setItem('hle-memory-said', memoryShort()); closeModal(startClick); } }, 'Start anyway')] });
  return false;
}
// The System page, at one of its sections.
function libraryTo(name) {
  shut.delete('system:' + name);
  go('system');
  const e = document.getElementById('sec-' + ('system:' + name).replace(/[^a-z0-9]+/gi, '-'));
  if (e) e.scrollIntoView({ block: 'start' });
}

// ---------------------------------------------------------------------------------------------
// This PC: what to put right
function fixGo(id, undo) {
  if (libFixing) return;
  libFixing = id;
  render();
  post((undo ? 'fixUndo\n' : 'fixDo\n') + id);
}
function needTags(admin, restart) {
  const t = [admin ? 'Asks for administrator' : null, restart ? 'Needs a restart' : null].filter(Boolean);
  return t.length ? h('span', { class: 'library-needs' }, t.map(x => h('span', { class: 'library-need' }, icon(x[0] === 'A' ? 'lock' : 'update'), x))) : null;
}
// Under a row of Home's checks: what its button asks of the player.
function libraryNeeds(r) {
  const todo = ['bad', 'warn', 'news', 'note'].includes(r.level) && (r.acts || []).length;
  return todo ? needTags(r.admin || (r.level !== 'note' && ['pagefile', 'nvheap'].includes(r.id)), r.restart) : null;
}
// What can stop the game or slow it much; the rest only could be better.
const fixFirst = f => ['gpu', 'pagefile', 'nvheap'].includes(f.id);
const fixesOpen = () => libList(libFixes).filter(f => !f.done).sort((a, b) => fixFirst(b) - fixFirst(a) || (b.id === 'gpu') - (a.id === 'gpu'));
const gpuWrong = () => !!(libGpu && Array.isArray(libGpu.cards) && libGpu.cards.length > 1 && libGpu.now !== 'high');
const noiseWords = l => l.map(x => String(x.name)).join(', ');

// This file's rows among Home's checks (statusRows).
function libraryStatus(add) {
  if (run) return;
  if (libRoom && libRoom.freeMb >= 0) {
    if (roomShort()) add({ id: 'room', name: 'Disk room', level: 'warn', state: 'Not enough', info: roomWords(), acts: [{ label: 'See the caches', icon: 'files', id: 'fix-room', onclick: () => libraryTo('Caches') }] });
    else add({ id: 'room', name: 'Disk room', level: 'ok', state: 'Enough', info: L(`${libSize(libRoom.freeMb * 1048576)} free on ${libRoom.drive}`, `${libSize(libRoom.freeMb * 1048576)} liberi su ${libRoom.drive}`) });
  }
  if (libFiles && libFiles.known) {
    const n = filesOdd();
    if (n) add({ id: 'files', name: 'Game files', level: 'warn', state: n === 1 ? 'One is not as it was' : L(`${n} are not as they were`, `${n} non sono come prima`), info: filesWords(), acts: [{ label: 'See which', icon: 'files', id: 'fix-files', onclick: filesList }] });
    else add({ id: 'files', name: 'Game files', level: 'ok', state: 'All in place', info: L(`${num(libFiles.count)} files`, `${num(libFiles.count)} file`) });
  }
  // The card is said on Home too; the rest of what could be better is one line there.
  const gpu = libList(libFixes).find(f => f.id === 'gpu'), own = libList(libFixes).filter(f => !['gpu', 'pagefile', 'nvheap'].includes(f.id)), open = own.filter(f => !f.done);
  if (gpu ? !gpu.done : gpuWrong()) add({ id: 'gpu', name: 'Graphics card', level: 'warn', state: (gpu && gpu.now) || 'Windows decides', info: gpuWrong() ? gpuWords() : gpu.after || '', admin: gpu && gpu.admin, restart: gpu && gpu.restart,
    acts: [{ label: libFixing === 'gpu' ? 'Working…' : 'Fix', icon: 'tuning', go: true, id: 'fix-gpu', title: 'The game always gets the fast card', disabled: !!libFixing, onclick: () => (gpu ? fixGo('gpu') : post('gpuChoiceSet\nhigh')) }] });
  else if (gpu || (libGpu && (libGpu.cards || []).length > 1)) add({ id: 'gpu', name: 'Graphics card', level: 'ok', state: 'The fast one', info: (libGpu && libGpu.ours) || '' });
  if (open.length) add({ id: 'windows', name: "Windows' settings", level: 'note', state: open.length === 1 ? 'One could be better' : L(`${open.length} could be better`, `${open.length} migliorabili`), info: open.map(f => tr(f.title)).join(', '), acts: [{ label: 'See them', icon: 'tuning', id: 'fix-windows', onclick: () => libraryTo('Checks') }] });
  else if (own.length) add({ id: 'windows', name: "Windows' settings", level: 'ok', state: 'As they should be', info: own.map(f => tr(f.title)).join(', ') });
  const loud = libList(libNoise).filter(x => x.level === 'bad' || x.level === 'warn');
  if (loud.length) {
    const top = loud.some(x => x.level === 'bad');
    add({ id: 'noise', name: 'Other programs', level: top ? 'warn' : 'note', state: noiseWords(loud), info: loud.map(x => tr(x.what)).join(' '), acts: [{ label: 'See them', icon: 'search', only: !top, id: 'fix-noise', onclick: () => libraryTo('Checks') }] });
  }
}

const gpuWords = () => L(`This PC has ${libGpu.cards.length} graphics cards. The game needs the fast one${libGpu.ours ? ', ' + libGpu.ours : ''}.`, `Questo PC ha ${libGpu.cards.length} schede video. Al gioco serve quella veloce${libGpu.ours ? ', ' + libGpu.ours : ''}.`);
const filesOdd = () => (libFiles ? [libFiles.missing, libFiles.changed].reduce((n, l) => n + (Array.isArray(l) ? l.length : 0), 0) : 0);
function filesWords() {
  const a = (libFiles.missing || []).length, b = (libFiles.changed || []).length;
  return [a ? L(`${a} missing`, a === 1 ? '1 manca' : `${a} mancano`) : '', b ? L(`${b} of another size`, `${b} di un'altra misura`) : ''].filter(Boolean).join(', ') + '. ' + tr('An update of the game changes them too.');
}
function filesList() {
  const part = (name, l) => (l && l.length ? [h('div', { class: 'library-day' }, name), h('div', { class: 'library-paths selectable' }, l.slice(0, 400).map(x => h('div', null, document.createTextNode(String(x)))))] : null);
  dialog({ title: 'Game files', body: () => [
    h('p', { class: 'lead' }, 'Looked at by name and size against the list kept from a start that went well. If you did not update the game, repair it from the store you got it from. If you did, keep the new list.'),
    part('No longer there', libFiles.missing), part('Of another size', libFiles.changed)],
  foot: () => [h('button', { class: 'ghost', id: 'files-keep', disabled: !!run, onclick: () => { closeModal(); libFilesBusy = true; render(); post('titleFiles\nremember'); } }, 'Keep the new list'),
    h('button', { class: 'primary', id: 'files-again', onclick: () => { closeModal(); libraryLook(); render(); } }, 'Look again')] });
}

// The System page's first section. Null while the program has said nothing of it.
function libraryChecks(q, groups, names, counts) {
  if (q && !'put right first fix restore disk room space graphics card laptop overlay programs game mode files check'.includes(q)) return;
  const open = fixesOpen(), fine = libList(libFixes).filter(f => f.done), cards = checkCards();
  if (!open.length && !fine.length && !cards.length) return;
  const row = f => h('div', { class: 'library-fix' + (f.done ? ' done' : fixFirst(f) ? ' first' : ''), id: 'library-fix-' + f.id },
    h('span', { class: 'library-mark' }, f.done ? icon('check') : null),
    h('div', { class: 'library-fixtext' }, h('b', null, f.title),
      f.done ? h('span', { class: 'note' }, f.now || f.after || '')
        : h('span', { class: 'library-change' }, h('span', null, f.now || f.before || '?'), h('i', { 'aria-hidden': 'true' }, '\u2192'), h('span', { class: 'to' }, f.after || '')),
      f.done ? null : needTags(f.admin, f.restart)),
    f.done ? (f.canUndo ? h('button', { class: 'ghost small', id: 'library-undo-' + f.id, disabled: !!libFixing || !!run, title: f.before ? L(`Back to: ${tr(f.before)}`, `Torna a: ${tr(f.before)}`) : null, onclick: () => fixGo(f.id, true) }, libFixing === f.id ? 'Working…' : 'Put it back') : null)
      : h('button', { class: open[0] === f && fixFirst(f) ? 'primary' : 'ghost', id: 'library-do-' + f.id, disabled: !!libFixing || !!run, title: run ? 'Not while the game runs' : null, onclick: () => fixGo(f.id) }, libFixing === f.id ? 'Working…' : 'Fix'));
  const total = open.length + fine.length, first = open.filter(fixFirst).length, soft = open.length - first;
  const head = [first ? (first === 1 ? tr('One thing to put right') : L(`${first} things to put right`, `${first} cose da sistemare`)) : '',
    soft ? (soft === 1 ? tr('One could be better') : L(`${soft} could be better`, `${soft} migliorabili`)) : ''].filter(Boolean).join(', ');
  const list = !total ? null : h('div', { class: 'card library-fixes' },
    h('div', { class: 'library-fixhead' }, slice(54, 100 * fine.length / total),
      h('div', { style: 'flex:1;min-width:0' }, h('b', null, head || 'Windows is set as it should be'),
        h('div', { class: 'note' }, open.length ? 'On the left what Windows has now, on the right what it becomes. Each one can be put back.' : 'Nothing to do here.')),
      fine.length ? h('button', { class: 'ghost small', id: 'library-fine', 'aria-expanded': String(libFineOpen), onclick: () => { libFineOpen = !libFineOpen; render(); } },
        libFineOpen ? 'Hide' : L(`${fine.length} already set`, fine.length === 1 ? '1 già a posto' : `${fine.length} già a posto`)) : null),
    open.map(row), libFineOpen ? fine.map(row) : null);
  groups.unshift(secBox('system', 'Checks', h('div', { class: 'library-checks' }, list, cards.length ? h('div', { class: 'library-cards' }, cards) : null), 0));
  names.unshift('Checks');
  counts.unshift(open.length);
}

// One small card of the checks: a name, a word, a line, its buttons.
function checkCard(id, k, level, v, s, acts) {
  return h('div', { class: 'library-card ' + level, id: 'library-' + id }, h('span', { class: 'k' }, k), h('span', { class: 'v' }, v), h('div', { class: 's' }, s),
    acts && acts.length ? h('div', { class: 'library-acts' }, acts) : null);
}
function checkCards() {
  const out = [], b = (label, id, onclick, o) => h('button', Object.assign({ class: 'ghost small', id, onclick }, o || {}), label);
  if (libRoom && libRoom.freeMb >= 0) {
    const short = roomShort();
    out.push(checkCard('room', 'Disk room', short ? 'warn' : 'ok', L(`${libSize(libRoom.freeMb * 1048576)} free`, `${libSize(libRoom.freeMb * 1048576)} liberi`),
      libRoom.needMb > 0 ? L(`The next start needs up to ${libSize(libRoom.needMb * 1048576)} on ${libRoom.drive}`, `Il prossimo avvio ne usa fino a ${libSize(libRoom.needMb * 1048576)} su ${libRoom.drive}`) : L(`The next start needs no more on ${libRoom.drive}`, `Al prossimo avvio non ne servono altri su ${libRoom.drive}`),
      short ? [b('See the caches', 'library-room-go', () => libraryTo('Caches'))] : null));
  }
  if (libFiles) {
    const n = filesOdd(), look = b(libFilesBusy ? 'Looking…' : 'Look again', 'library-files-look', () => { libraryLook(); render(); }, { disabled: libFilesBusy || !!run });
    if (!libFiles.known) out.push(checkCard('files', 'Game files', '', 'Not kept yet', 'After a start that goes well, their names and sizes are kept here, to find what goes missing.',
      [b(libFilesBusy ? 'Looking…' : 'Keep them now', 'library-files-keep', () => { libFilesBusy = true; render(); post('titleFiles\nremember'); }, { disabled: libFilesBusy || !!run })]));
    else if (n) out.push(checkCard('files', 'Game files', 'warn', n === 1 ? 'One is not as it was' : L(`${n} are not as they were`, `${n} non sono come prima`), filesWords(), [b('See which', 'library-files-list', filesList), look]));
    else out.push(checkCard('files', 'Game files', 'ok', 'All in place', L(`${num(libFiles.count)} files, by name and size${libFiles.when ? ', as on ' + libWhen(libFiles.when) : ''}.`, `${num(libFiles.count)} file, per nome e misura${libFiles.when ? ', come il ' + libWhen(libFiles.when) : ''}.`), [look]));
  }
  if (libGpu && Array.isArray(libGpu.cards) && libGpu.cards.length > 1 && !libList(libFixes).some(f => f.id === 'gpu')) {
    const high = libGpu.now === 'high';
    out.push(checkCard('gpu', 'Graphics card', high ? 'ok' : 'warn', high ? 'The fast one' : 'Windows decides', high ? libGpu.cards.join(', ') : gpuWords(),
      [h('div', { class: 'seg', role: 'radiogroup', 'aria-label': tr('Graphics card') }, [['high', 'Fast'], ['auto', 'Windows decides']].map(([v, label]) =>
        h('button', { class: (v === 'high') === high ? 'on' : null, id: 'library-gpu-' + v, role: 'radio', 'aria-checked': String((v === 'high') === high), disabled: !!run, onclick: () => post('gpuChoiceSet\n' + v) }, label)))]));
  }
  if (libNoise) {
    const top = libNoise.some(x => x.level === 'bad') ? 'bad' : libNoise.some(x => x.level === 'warn') ? 'warn' : 'ok';
    out.push(checkCard('noise', 'Other programs', libNoise.length ? top : 'ok', libNoise.length ? L(`${libNoise.length} to know about`, libNoise.length === 1 ? '1 da conoscere' : `${libNoise.length} da conoscere`) : 'None in the way',
      libNoise.length ? h('ul', null, libNoise.map(x => h('li', null, h('b', { style: 'color:' + ({ bad: 'var(--bad)', warn: 'var(--warn)' }[x.level] || 'var(--text)') }, document.createTextNode(String(x.name))), ' ', x.what)))
        : 'No overlay or controller program known to disturb the game is open.',
      [b('Look again', 'library-noise-look', () => post('noise'))]));
  }
  if (libMode && typeof libMode.on === 'boolean' && !libList(libFixes).some(f => f.id === 'gamemode')) {
    out.push(checkCard('mode', "Windows' Game Mode", libMode.on ? 'ok' : '', libMode.on ? 'On' : 'Off', libMode.on ? 'Windows puts the game before what runs in the background.' : 'With it on, Windows puts the game before what runs in the background.',
      [b('Open its page', 'library-mode-open', () => post('gameModeOpen'))]));
  }
  const rank = e => (e.classList.contains('bad') ? 0 : e.classList.contains('warn') ? 1 : 2);
  return out.sort((a, b) => rank(a) - rank(b));
}

// ---------------------------------------------------------------------------------------------
// The caches, part by part. Null (the page's own section stays) until the program says what each weighs.
const CACHE_PARTS = [
  ['pipelines', 'Pipelines', "Made at the game's menu: the longest to make again."],
  ['shaders', 'Translations', "The game's shaders, translated for this PC."],
  ['driver', "The driver's own", 'What the graphics driver keeps of them.'],
];
function libraryCaches() {
  const c = caches, w = c && c.bytes;
  if (!w) return null;
  const off = emptying || !!run || planBusy, parts = CACHE_PARTS.filter(([k]) => typeof w[k] === 'number'), sum = parts.reduce((n, [k]) => n + w[k], 0);
  const empty = (part, name) => ask(part === 'textures'
    ? L(`Empty the unpacked textures (${libSize(w.textures)})? The game unpacks them again while you play. The other parts stay.`, `Svuotare le texture già aperte (${libSize(w.textures)})? Il gioco le apre di nuovo mentre giochi. Le altre parti restano.`)
    : part === 'all'
    ? L(`Empty all the caches (${libSize(sum)})? The next start makes them again at the game's menu, and takes longer.`, `Svuotare tutte le cache (${libSize(sum)})? Il prossimo avvio le rifà al menu del gioco, e ci mette di più.`)
    : L(`Empty "${name}" (${libSize(w[part])})? The next start makes it again, and takes longer. The other parts stay.`, `Svuotare "${tr(name)}" (${libSize(w[part])})? Il prossimo avvio la rifà, e ci mette di più. Le altre parti restano.`),
  'Empty', 'Keep', () => { emptying = true; cacheSay = null; render(); post('emptyCaches\n' + part); });
  return h('div', { class: 'card pane' },
    h('div', { class: 'library-weight' }, h('b', null, libSize(sum)), h('span', { class: 'note selectable', title: c.dir }, c.dir)),
    h('div', { class: 'library-bar', 'aria-hidden': 'true' }, parts.map(([k], i) => (w[k] > 0 ? h('i', { class: 'k' + (i + 1), style: `flex-grow:${Math.max(w[k], sum / 80)}` }) : null))),
    parts.map(([k, name, about], i) => h('div', { class: 'library-part' }, h('i', { class: 'k' + (i + 1) }), h('div', { style: 'flex:1;min-width:0' }, h('b', null, name), h('div', { class: 'note' }, about)),
      h('span', { class: 'n' }, libSize(w[k])), h('button', { class: 'ghost small', id: 'library-empty-' + k, disabled: off || !(w[k] > 0), title: run ? 'Not while the game runs' : null, onclick: () => empty(k, name) }, 'Empty'))),
    w.textures > 0 ? h('div', { class: 'library-part apart' }, h('i', null), h('div', { style: 'flex:1;min-width:0' }, h('b', null, 'Unpacked textures'), h('div', { class: 'note' }, "Counted apart: they only take room. Emptied, the game unpacks them again while you play.")),
      h('span', { class: 'n' }, libSize(w.textures)), h('button', { class: 'ghost small', id: 'library-empty-textures', disabled: off, title: run ? 'Not while the game runs' : null, onclick: () => empty('textures') }, 'Empty')) : null,
    h('div', { class: 'note' }, 'What the game asked for is always kept: the caches are made again from that list, by themselves.'),
    h('div', { class: 'btnrow' },
      h('button', { class: 'ghost', id: 'empty-caches', disabled: off || !sum, onclick: () => empty('all') }, emptying ? 'Emptying…' : 'Empty all'),
      c.canMove ? h('button', { class: 'ghost', id: 'library-move', disabled: off, title: 'You pick the folder; the caches are copied there first, then used from there', onclick: () => post('cacheMove') }, 'Move to another disk…') : null,
      h('button', { class: 'ghost', id: 'open-caches', disabled: !c.there, onclick: () => post('open\ncaches') }, 'Open the folder'),
      cacheSay && cacheSay.text ? h('span', { class: 'say', style: 'color:' + (LEVEL[cacheSay.level] || 'var(--soft)') }, cacheSay.text) : null));
}

// ---------------------------------------------------------------------------------------------
// The saves: names, days, zips
const savesHasNames = sv => !!sv && [sv.mine, sv.last, ...libList(sv.others)].some(o => o && has(o, 'name'));
function libraryZip(busy, why) {
  return savesHasNames(saves) ? h('button', { class: 'ghost', id: 'saves-zip', disabled: busy, title: why || 'They join the other saves: nothing of yours is replaced', onclick: () => post('savesZip') }, icon('down', 'width:15px;height:15px'), ' ', 'Bring in a zip…') : null;
}
// Under the name of another folder of saves: where it comes from, and whose it is.
function libraryPlace(o) {
  if (!o.zip && !o.otherProfile) return null;
  return h('div', { class: 'library-place' + (o.otherProfile ? ' warn' : '') }, o.zip ? h('span', null, 'From a zip.') : null, o.zip && o.otherProfile ? ' ' : null,
    o.otherProfile ? h('span', null, "Saved by another player's profile: left as they are, the game may not show them.") : null);
}
const backupWhy = dir => { const m = /-(auto|before-restore|before-copy|before-slots|before-update|update)$/i.exec(String(dir).replace(/[\\/]+$/, '')); return !m ? '' : { auto: 'before a start', 'before-restore': 'before a restore', 'before-copy': 'before a copy', 'before-slots': 'before a slot change' }[m[1].toLowerCase()] || 'before an update'; };
// The backups by day, each with the name the player gave it. o: { busy, why, restore }
function libraryBackups(sv, list, o) {
  if (!list.length) return null;
  const names = savesHasNames(sv), days = [], few = !savesAll.has('backups') && list.length > 7;
  for (const b of few ? list.slice(0, 6) : list) {
    const w = backupWhen(b, sv), k = /^(\d{4})(\d\d)(\d\d)(\d\d)(\d\d)$/.exec(w.key);
    const day = k ? dayText(new Date(+k[1], k[2] - 1, +k[3], +k[4], +k[5]).getTime() / 1000) : L('No date', 'Senza data');
    const item = { b, at: k ? k[4] + ':' + k[5] : '' };
    if (days.length && days[days.length - 1].day === day) days[days.length - 1].items.push(item); else days.push({ day, items: [item] });
  }
  const save = () => { const n = libNaming; libNaming = null; savesBusy = true; render(); post(`savesName\n${n.data}\n${n.text.trim()}`); };
  const row = ({ b, at }) => {
    const n = newestSave(b.saves), why = backupWhy(b.data), now = libNaming && libNaming.data === b.data;
    return h('div', { class: 'library-backup', title: b.data }, h('span', { class: 'at' }, at),
      now ? h('input', { class: 'textin', id: 'backup-name', value: libNaming.text, maxlength: '60', placeholder: 'A name for this backup', 'aria-label': 'A name for this backup', spellcheck: 'false',
        oninput: e => { libNaming.text = e.target.value; }, onkeydown: e => { if (e.key === 'Enter') save(); if (e.key === 'Escape') { e.stopPropagation(); libNaming = null; render(); } } })
        : h('div', { class: 'nm' }, h('b', null, b.name ? document.createTextNode(String(b.name)) : n ? document.createTextNode(saveName(n)) : 'No saves in it'),
          h('small', null, [b.name && n ? saveName(n) : '', L(`${b.saves.length} save${b.saves.length === 1 ? '' : 's'}`, `${b.saves.length} salvatagg${b.saves.length === 1 ? 'io' : 'i'}`), tr(why)].filter(Boolean).join(', '))),
      now ? [h('button', { class: 'primary small', id: 'backup-name-ok', onclick: save }, 'Keep'), h('button', { class: 'ghost small', id: 'backup-name-no', onclick: () => { libNaming = null; render(); } }, 'Cancel')]
        : [names ? h('button', { class: 'x', id: 'backup-pen-' + b.data, disabled: o.busy, title: 'Give it a name', 'aria-label': 'Give it a name',
          onclick: () => { libNaming = { data: b.data, text: b.name || '' }; render(); const i = document.getElementById('backup-name'); if (i) { i.focus(); i.select(); } } }, icon('pencil', 'width:15px;height:15px')) : null,
        h('button', { class: 'ghost small', disabled: o.busy, title: o.why, onclick: () => o.restore(b) }, 'Restore')]);
  };
  const auto = optLabel('AutoBackup', offered('AutoBackup').find(x => x[0] === S.AutoBackup) || offered('AutoBackup')[0], true);
  return h('div', { class: 'card library-backups' }, days.map(d => [h('div', { class: 'hday' }, d.day), d.items.map(row)]),
    h('div', { class: 'library-foot' }, few ? h('button', { class: 'ghost small', id: 'backups-all', onclick: () => { savesAll.add('backups'); render(); } }, L(`Show all ${list.length}`, `Mostra tutti e ${list.length}`)) : null,
      h('span', { class: 'note', style: 'flex:1' }, nameOf('AutoBackup'), ': ', auto), h('button', { class: 'more', id: 'autobackup-settings', onclick: () => go('settings') }, 'Change in Settings')));
}

// ---------------------------------------------------------------------------------------------
// The Library: photos, then mods
function renderLibrary() {
  const parts = [];
  if (libPhotos) parts.push([libPhotos.length, photosPart]);
  if (libMods) parts.push([libMods.items.length, modsPart]);
  if (!parts.length) return h('div', { class: 'scroll' }, h('div', { class: 'waitline' }, slice(34), h('span', null, 'Looking…')));
  // What is there first; with both, the pictures.
  parts.sort((a, b) => (b[0] > 0) - (a[0] > 0));
  setTimeout(photoWatch, 0);
  return h('div', { class: 'scroll library', 'data-scroll': 'tab-library' }, parts.map(([, f]) => f()));
}
const libHead = (title, note, acts) => h('div', { class: 'library-head' }, h('h2', null, title), note ? h('span', { class: 'note' }, note) : null, h('span', { class: 'library-gap' }), acts);

// The pictures themselves come one by one, two at a time, only for the photos in sight (`photo`), and
// are made small here; the ones seen large last are kept whole.
const photoSmall = new Map(), photoBig = new Map(), photoAsked = new Map(), photoGone = new Set();
let photoWant = [], photoEyes = null, photoCols = 0;
function photoNext() {
  while (photoWant.length && photoAsked.size < 2) {
    const id = photoWant.shift();
    if (photoAsked.has(id)) continue;
    // No answer: the next ones have their turn, this one stays without its picture.
    photoAsked.set(id, setTimeout(() => { photoAsked.delete(id); photoGone.add(id); photoShow(id); photoNext(); }, 15000));
    post('photo\n' + id);
  }
}
function photoGet(id, first) {
  if (photoGone.has(id) || photoAsked.has(id) || (!first && (photoSmall.has(id) || photoWant.includes(id)))) return;
  photoWant = photoWant.filter(x => x !== id);
  if (first) photoWant.unshift(id); else photoWant.push(id);
  photoNext();
}
function photoCame(id, url) {
  clearTimeout(photoAsked.get(id));
  photoAsked.delete(id);
  if (typeof url !== 'string' || !url.startsWith('data:image/jpeg;base64,')) { photoGone.add(id); photoShow(id); photoNext(); return; }
  if (libLook === id) {
    photoBig.set(id, url);
    if (photoBig.size > 3) photoBig.delete(photoBig.keys().next().value);
    photoShow(id);
  }
  if (!photoSmall.has(id)) {
    const p = new Image();
    p.onerror = () => { photoGone.add(id); photoShow(id); };
    p.onload = () => {
      const w = Math.min(760, p.naturalWidth), c = document.createElement('canvas');
      c.width = w;
      c.height = Math.max(1, Math.round(w * p.naturalHeight / p.naturalWidth));
      const g = c.getContext('2d');
      g.imageSmoothingQuality = 'high';
      g.drawImage(p, 0, 0, c.width, c.height);
      photoSmall.set(id, c.toDataURL('image/jpeg', 0.84));
      photoShow(id);
    };
    p.src = url;
  }
  photoNext();
}
// A picture that came is put in its place, with nothing else drawn again.
function photoShow(id) {
  const small = photoSmall.get(id);
  for (const e of document.querySelectorAll('.library-photo')) if (e.dataset.photo === id) photoFill(e, small);
  const look = document.querySelector('.library-look'), src = photoBig.get(id) || small;
  if (!look || libLook !== id) return;
  const big = document.getElementById('library-big');
  if (src && big) { big.src = src; big.hidden = false; }
  else if (src) look.replaceChildren(h('img', { id: 'library-big', alt: '', src }));
  else if (photoGone.has(id)) look.replaceChildren(h('span', { class: 'note' }, 'This picture could not be read.'));
}
function photoFill(e, url) {
  if (url && !e.querySelector('img')) e.prepend(h('img', { src: url, alt: '', draggable: 'false', class: still() ? null : 'came' }));
  e.classList.toggle('gone', !url && photoGone.has(e.dataset.photo));
}
function photoWatch() {
  if (photoEyes) photoEyes.disconnect();
  if (page !== 'library') return;
  photoEyes = photoEyes || new IntersectionObserver(l => { for (const x of l) if (x.isIntersecting) photoGet(x.target.dataset.photo); }, { rootMargin: '120px' });
  document.querySelectorAll('.library-photo').forEach(e => photoEyes.observe(e));
}
const photoFit = () => Math.max(3, Math.min(7, Math.round((document.getElementById('main').clientWidth - 64) / 236)));
window.addEventListener('resize', () => { if (page === 'library' && photoFit() !== photoCols) render(); });

function photosSave(ids) {
  libSaving = true;
  libSaved = null;
  render();
  post('photosExport\n' + (ids ? ids.join(',') : 'all'));
}
function photosPart() {
  const all = libPhotos, n = all.length;
  if (!n) return h('section', { class: 'library-part1' }, libHead('Photos'), h('div', { class: 'card library-none' }, h('span', { class: 'library-frame', 'aria-hidden': 'true' }, slice(54, 0)),
    h('div', null, h('b', null, 'No photos yet'), h('div', { class: 'note' }, 'The ones you keep in the game show up here, ready to save to your Pictures folder.'))));
  photoCols = photoFit();
  const few = 1 + 2 * (photoCols - 2), more = !libPhotoAll && n > few;
  const one = (p, i, rest) => {
    const on = libPicked.has(p.id);
    const e = h('div', { class: 'library-photo' + (on ? ' on' : '') + (i === 0 ? ' first' : ''), 'data-photo': p.id, 'data-cut': 'ok' },
      h('button', { class: 'see', id: 'photo-' + p.id, 'aria-label': rest ? L(`Show all ${n}`, `Mostra tutte e ${n}`) : L('Photo of ', 'Foto del ') + libWhen(p.when), onclick: () => { if (rest) { libPhotoAll = true; render(); } else photoOpen(p.id); } },
        rest ? h('span', { class: 'rest' }, '+' + rest) : h('span', { class: 'when' }, libWhen(p.when))),
      rest ? null : h('button', { class: 'pick', id: 'photo-pick-' + p.id, role: 'checkbox', 'aria-checked': String(on), 'aria-label': 'Choose this photo', onclick: () => { if (on) libPicked.delete(p.id); else libPicked.add(p.id); render(); } }, icon('check')));
    photoFill(e, photoSmall.get(p.id));
    return e;
  };
  const picked = libPicked.size, grid = (list, first) => h('div', { class: 'library-photos', style: `--cols:${photoCols}` }, list.map((p, i) => one(p, first ? i : -1, more && i === few - 1 ? n - few + 1 : 0)));
  const days = [];
  if (libPhotoAll) for (const p of all.slice(0, 400)) { const d = dayText(p.when); if (days.length && days[days.length - 1][0] === d) days[days.length - 1][1].push(p); else days.push([d, [p]]); }
  return h('section', { class: 'library-part1' + (picked ? ' picking' : '') },
    libHead('Photos', String(n), [
      picked ? h('button', { class: 'side quiet', id: 'photos-none', onclick: () => { libPicked.clear(); render(); } }, 'Choose none') : null,
      libPhotoAll && n > few ? h('button', { class: 'ghost', id: 'photos-few', onclick: () => { libPhotoAll = false; render(); } }, 'Show fewer') : null,
      h('button', { class: picked ? 'primary' : 'ghost', id: 'photos-save', disabled: libSaving, onclick: () => photosSave(picked ? [...libPicked] : null) },
        libSaving ? 'Saving…' : picked ? L(`Save ${picked} to Pictures`, `Salva ${picked} in Immagini`) : 'Save all to Pictures')]),
    libSaved ? h('div', { class: 'strip ' + (libSaved.count ? 'ok' : 'warn'), id: 'photos-saved' }, h('div', { class: 't' }, h('b', null, libSaved.count ? L(`${libSaved.count} photo${libSaved.count === 1 ? '' : 's'} saved`, libSaved.count === 1 ? '1 foto salvata' : `${libSaved.count} foto salvate`) : 'Nothing new to save'),
      h('span', { class: 'whole selectable' }, document.createTextNode(libSaved.folder))),
    h('div', { class: 'a' }, libSaved.canOpen ? statusAct({ label: 'Open', icon: 'files', id: 'photos-open', onclick: () => post('photosOpen') }) : null,
      h('button', { class: 'x', id: 'photos-saved-close', 'aria-label': 'Close', onclick: () => { libSaved = null; render(); } }, '\u2715'))) : null,
    libPhotoAll ? days.map(([d, l]) => [h('div', { class: 'library-day' }, d), grid(l, false)]) : grid(all.slice(0, few), n >= 3),
    libPhotoAll && n > 400 ? h('div', { class: 'note' }, 'The newest 400 are here. Save all to Pictures takes them all.') : null);
}

// One photo, large: the arrows go to the next, Escape closes.
let libLook = null;
function photoOpen(id) {
  libLook = id;
  // One that did not come before is asked for again.
  photoGone.delete(id);
  if (!photoBig.has(id)) photoGet(id, true);
  const at = libPhotos.findIndex(p => p.id === id), p = libPhotos[at];
  dialog({ title: libWhen(p.when) || 'Photo', wide: true, photo: true,
    body: () => { const src = photoBig.get(id) || photoSmall.get(id); return h('div', { class: 'library-look' }, src ? null : slice(54), h('img', { id: 'library-big', alt: '', src: src || null, hidden: !src })); },
    foot: () => [h('span', { class: 'note', style: 'flex:1' }, L(`${at + 1} of ${libPhotos.length}`, `${at + 1} di ${libPhotos.length}`)),
      h('button', { class: 'ghost', id: 'photo-back', disabled: at <= 0, onclick: () => photoStep(-1) }, 'Newer'), h('button', { class: 'ghost', id: 'photo-next', disabled: at >= libPhotos.length - 1, onclick: () => photoStep(1) }, 'Older'),
      h('button', { class: 'primary', id: 'photo-save', disabled: libSaving, onclick: () => closeModal(() => photosSave([id])) }, 'Save to Pictures')] });
}
function photoStep(d) {
  const at = libPhotos.findIndex(p => p.id === libLook), to = libPhotos[at + d], had = document.activeElement && document.activeElement.id;
  if (!to) return;
  photoOpen(to.id);
  const e = had && document.getElementById(had);
  if (e && !e.disabled) e.focus({ preventScroll: true });
}
document.addEventListener('keydown', e => {
  if (!modal || !modal.photo || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
  e.preventDefault();
  photoStep(e.key === 'ArrowRight' ? 1 : -1);
});

// ---------------------------------------------------------------------------------------------
// Mods
const modsOff = () => S.Mods === 'off';
function modAdd(files) {
  dialog({ title: 'Add a mod',
    body: () => [h('p', { class: 'lead' }, 'A zip or a folder. It is copied into the mods folder; the original stays where it is.'),
      h('div', { class: 'strip warn' }, h('div', { class: 't' }, h('b', null, 'A mod can hold program code'), h('span', { class: 'whole' }, 'Code can do on this PC anything you can do. Add only what comes from someone you trust.')))],
    foot: () => [h('button', { class: 'ghost', id: 'mod-add-no', onclick: () => closeModal() }, 'Not now'),
      h('button', { class: 'primary', id: 'mod-add-yes', onclick: () => closeModal(() => { if (files) view.postMessageWithAdditionalObjects('modDrop', files); else post('modAdd'); }) }, files ? 'Add it' : 'Pick it…')] });
}
function modsPart() {
  const list = libMods.items, off = modsOff(), on = list.filter(x => x.on).length;
  const add = h('button', { class: list.length ? 'ghost' : 'primary', id: 'mod-add', disabled: !!run, title: run ? 'Not while the game runs' : null, onclick: () => modAdd() }, 'Add a mod…');
  const folder = h('button', { class: 'ghost', id: 'mods-open', title: libMods.folder || null, onclick: () => post('modsOpen') }, 'Open the folder');
  if (!list.length) return h('section', { class: 'library-part1' }, libHead('Mods', null, folder), h('div', { class: 'card library-none' }, h('span', { class: 'library-frame', 'aria-hidden': 'true' }, icon('puzzle')),
    h('div', { style: 'flex:1;min-width:0' }, h('b', null, 'No mods here'), h('div', { class: 'note' }, libMods.drop ? 'Drop a mod on this page (a zip, a folder or its file), or pick one. Each one can be turned off by itself.' : 'Pick a zip or a folder. Each one can be turned off by itself.')), add));
  const card = x => {
    const wait = libModBusy && libModBusy.name === x.name, lit = wait ? libModBusy.on : !!x.on, bad = lit && !off && x.last && x.last.ok === false;
    const say = off ? ['mute', 'Mods are off'] : !lit ? ['mute', L('Off', 'Spenta')] : bad ? ['bad', x.last.error || 'It did not load at the last start.'] : x.last && x.last.ok ? ['ok', 'Loaded at the last start'] : ['soft', 'Loads at the next start'];
    return h('div', { class: 'library-mod' + (lit && !off ? '' : ' off') + (bad ? ' bad' : '') },
      h('span', { class: 'library-tile', 'aria-hidden': 'true' }, icon('puzzle')),
      h('div', { class: 'library-modtext' }, h('b', { title: x.name, 'data-cut': 'ok' }, document.createTextNode(String(x.name))),
        h('span', { class: 'note' }, [x.files >= 0 ? L(`${num(x.files)} file${x.files === 1 ? '' : 's'}`, `${num(x.files)} file`) : '', libSize(x.bytes), x.code ? tr('program code') : ''].filter(Boolean).join(', ')),
        h('span', { class: 'said', style: `color:var(--${say[0]})` }, say[1])),
      h('button', { class: 'library-switch', id: 'mod-' + x.name, role: 'switch', 'aria-checked': String(lit), 'aria-label': String(x.name), disabled: !!run || off || !!libModBusy, title: run ? 'Not while the game runs' : null,
        onclick: () => { libModBusy = { name: x.name, on: !x.on }; render(); post(`modSet\n${x.name}\n${x.on ? 'off' : 'on'}`); } }, h('span', { class: 'sw' + (lit ? ' on' : '') }, h('i'))));
  };
  return h('section', { class: 'library-part1' }, libHead('Mods', off ? null : L(`${on} of ${list.length} on`, `${on} su ${list.length} accese`), [
    h('button', { class: 'library-master', id: 'mods-all', role: 'switch', 'aria-checked': String(!off), title: 'Turns them all off at once, to see if a mod is the cause of something', onclick: () => setChoice('Mods', off ? 'on' : 'off') }, h('span', { class: 'sw' + (off ? '' : ' on') }, h('i')), 'Use mods'), folder, add]),
  h('div', { class: 'library-mods' }, list.map(card)),
  libMods.drop && !run ? h('div', { class: 'note' }, 'A mod can also be dropped on this page: a zip, a folder or its file.') : null);
}

// A file dropped on the window never opens in it. On this page, and when the program takes it, it is a mod.
const dropMine = () => page === 'library' && !!(libMods && libMods.drop) && !run && !modal && !!view && typeof view.postMessageWithAdditionalObjects === 'function';
document.addEventListener('dragover', e => {
  e.preventDefault();
  e.dataTransfer.dropEffect = dropMine() ? 'copy' : 'none';
  document.body.classList.toggle('library-drop', dropMine());
});
document.addEventListener('dragleave', e => { if (!e.relatedTarget) document.body.classList.remove('library-drop'); });
document.addEventListener('drop', e => {
  e.preventDefault();
  document.body.classList.remove('library-drop');
  const f = [...e.dataTransfer.files];
  if (dropMine() && f.length) modAdd(f);
});
