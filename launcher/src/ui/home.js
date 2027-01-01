// Home, the slice, and what is the same on every page: the state in its head, the strip of the long
// works, the ring round what the keyboard or a controller is on, and what moves (main.rs page() pastes
// this file into index.html's script). Its looks are in citrone.css.

// ---------------------------------------------------------------------------------------------
// The slice: the launcher's one picture. How far a wait is, segment by segment; the place of the logo;
// the mark of what is chosen.

// The logo (ui/logo.svg) as an image of its own: its colours and names stay inside it.
const LOGO_URL = LOGO ? 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(LOGO) : '';
function logo(px) {
  return h('img', { class: 'logo', src: LOGO_URL, alt: '', draggable: 'false', style: px ? `width:${px}px;height:${px}px` : null });
}

// One segment of a round cut in `n`: straight sides at the same distance `gap` from its neighbours',
// from `r0` to `r1`, its corners rounded by a stroke `w` wide of its own colour.
function segmentPath(c, n, i, r0, r1, gap, w) {
  const mid = (i + 0.5) * 2 * Math.PI / n - Math.PI / 2, g = gap + w / 2;
  const half = r => Math.max(0, Math.PI / n - Math.asin(Math.min(1, g / r)));
  const from = Math.max(r0 + w / 2, g / Math.sin(Math.PI / n)), to = Math.max(from + 0.1, r1 - w / 2);
  const p = (r, a) => (c + r * Math.cos(a)).toFixed(1) + ' ' + (c + r * Math.sin(a)).toFixed(1);
  const a0 = half(from), a1 = half(to);
  return `M${p(from, mid - a0)}L${p(to, mid - a1)}A${to.toFixed(1)} ${to.toFixed(1)} 0 0 1 ${p(to, mid + a1)}L${p(from, mid + a0)}`
    + (a0 > 0.001 ? `A${from.toFixed(1)} ${from.toFixed(1)} 0 0 0 ${p(from, mid - a0)}` : '') + 'Z';
}

function svgNode(html) {
  const w = document.createElement('span');
  w.innerHTML = html;
  return w.firstChild;
}

// A small slice, `px` wide: `percent` of it full, or turning while nobody knows how long it takes.
function slice(px, percent) {
  const n = px < 26 ? 6 : 10, c = 50, r1 = 38, w = px < 26 ? 7 : 5, known = percent != null && percent >= 0;
  const full = known ? Math.max(0, Math.min(100, percent)) / 100 * n : 0;
  let s = `<svg class="slice${known ? '' : ' turn'}" width="${px}" height="${px}" viewBox="0 0 100 100" aria-hidden="true"${known ? '' : ` style="animation-delay:-${Math.round(performance.now() % 1600)}ms"`}><circle class="rind" cx="50" cy="50" r="46" stroke-width="${px < 26 ? 8 : 6}"/>`;
  for (let i = 0; i < n; i++) {
    const part = known ? Math.max(0, Math.min(1, full - i)) : 0;
    s += `<path class="seg${part >= 1 ? ' on' : ''}"${known ? '' : ` style="fill-opacity:${(0.12 + 0.88 * i / (n - 1)).toFixed(2)};stroke-opacity:${(0.12 + 0.88 * i / (n - 1)).toFixed(2)}"`} stroke-width="${w}" d="${segmentPath(c, n, i, 0, r1, 2.2, w)}"/>`;
    if (part > 0.12 && part < 1) s += `<path class="seg on" stroke-width="${w}" d="${segmentPath(c, n, i, 0, 14 + (r1 - 14) * part, 2.2, w)}"/>`;
  }
  return svgNode(s + '</svg>');
}

// Home's big slice, wider than its card: rind with the motto round it, pith, ten juicy segments.
// `mood`: full, dry (nothing to press Play for), sour (one segment knocked out), or `percent` full.
const MOTTO = 'FRESHLY SQUEEZED FROM SOURCE';
let artKept = null;       // { key, node }: drawn again only when it changes
function bigSlice(mood, percent) {
  const key = mood + '|' + (percent == null ? '' : Math.round(percent));
  if (artKept && artKept.key === key) return artKept.node;
  const c = 500, n = 10, r0 = 214, r1 = 424, gap = 8, w = 22;
  // The same drops every time: a counter in place of chance.
  let seed = 7;
  const next = () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
  const full = mood === 'dry' ? 0 : percent == null ? n : percent / 100 * n;
  let segs = '';
  for (let i = 0; i < n; i++) {
    const part = Math.max(0, Math.min(1, full - i)), mid = (i + 0.5) * 2 * Math.PI / n - Math.PI / 2;
    const out = mood === 'sour' && i === 7;
    const move = out ? ` transform="translate(${(Math.cos(mid) * 92 - 6).toFixed(0)} ${(Math.sin(mid) * 92 + 34).toFixed(0)}) rotate(-13 ${(c + Math.cos(mid) * 320).toFixed(0)} ${(c + Math.sin(mid) * 320).toFixed(0)})"` : '';
    if (part < 1 || out) segs += `<path class="hole" stroke-width="${w}" d="${segmentPath(c, n, i, r0, r1, gap, w)}"/>`;
    if (part <= 0.02) continue;
    const top = r0 + (r1 - r0) * Math.max(0.16, part);
    // The pulp: small drops, pointed toward the middle, in five rows that a counter shakes a little.
    let drops = '';
    for (let row = 0; row < 5; row++) {
      const far = r0 + 58 + row * 36, wide = Math.PI / n - Math.asin((gap + w * 0.75) / far), many = 3 + row;
      for (let k = 0; k < many; k++) {
        const rr = far + (next() - 0.5) * 26, a = mid + ((k + 0.5 + (next() - 0.5) * 0.5) / many * 2 - 1) * wide * 0.94;
        const len = 34 + next() * 24, fat = 5.5 + next() * 5, lit = next() > 0.4;
        if (rr > top - 14) continue;
        const cos = Math.cos(a), sin = Math.sin(a), at = (r, s) => (c + r * cos - s * sin).toFixed(1) + ' ' + (c + r * sin + s * cos).toFixed(1);
        drops += `<path class="${lit ? 'lit' : 'dim'}" d="M${at(rr - len, 0)}Q${at(rr - len * 0.3, fat)} ${at(rr, fat)}A${fat.toFixed(1)} ${fat.toFixed(1)} 0 0 0 ${at(rr, -fat)}Q${at(rr - len * 0.3, -fat)} ${at(rr - len, 0)}Z"/>`;
      }
    }
    segs += `<g class="juice${out ? ' out' : ''}" style="--n:${i}"><g${move}><path class="flesh" stroke-width="${w}" d="${segmentPath(c, n, i, r0, top, gap, w)}"/>${drops}</g></g>`;
  }
  const rr = 459, ring = `M${c} ${c + rr}A${rr} ${rr} 0 0 1 ${c} ${c - rr}A${rr} ${rr} 0 0 1 ${c} ${c + rr}`;
  const words = Array(4).fill(MOTTO).join('   \u25CF   ') + '   \u25CF   ';
  const svg = `<svg viewBox="0 0 1000 1000" aria-hidden="true"><defs><path id="rind-line" d="${ring}"/>`
    + `<linearGradient id="peel-shade" x1="0" y1="0" x2="0" y2="1"><stop class="p0" offset="0"/><stop class="p1" offset="1"/></linearGradient>`
    + `<linearGradient id="pulp-shade" x1="0" y1="0" x2="1" y2="1"><stop class="f0" offset="0"/><stop class="f1" offset="1"/></linearGradient></defs>`
    + `<circle class="zest" cx="500" cy="500" r="499"/><circle class="peel" cx="500" cy="500" r="488"/><circle class="pith" cx="500" cy="500" r="440"/>`
    + `<text class="motto"><textPath href="#rind-line" startOffset="0" textLength="${(2 * Math.PI * rr - 4).toFixed(0)}" lengthAdjust="spacing">${words}</textPath></text>`
    + `${segs}<circle class="core" cx="500" cy="500" r="190"/></svg>`;
  const node = h('div', { class: 'art is-' + mood, 'aria-hidden': 'true' }, svgNode(svg));
  artKept = { key, node };
  return node;
}
// The install window's banner has the same slice.
function heroBands() { return h('div', { class: 'stage', 'data-cut': 'ok' }, bigSlice('full'), h('div', { class: 'heart', 'aria-hidden': 'true' }, logo())); }

// ---------------------------------------------------------------------------------------------
// What is going on now, in one word for the program and a few for the player.
let cardMemory = null;    // the most the last matches used: { peakMb, budgetMb, when, settings } (init, `cardMemory`)
let stopAsked = false;    // Stop was pressed here: the end that follows is not a crash
let crashSeen = store.getItem('hle-crash-seen'); // the log of the crash put away, for the next openings too
function crashAway() {
  crashSeen = last.log;
  store.setItem('hle-crash-seen', last.log);
  render();
}
let runSince = 0;         // when `started` came, for the second click of a double one

// How far the start under way is: { percent (null: not known), step, of, text, left }; null once in the game.
function preparing() {
  if (!run) return null;
  const g = run.progress, l = run.launch;
  if (!run.preload && l && l.phase < l.of) return { percent: l.percent == null ? null : l.percent, step: l.phase + 1, of: l.of, text: tr(LAUNCH_WORDS[l.key] || l.key), left: l.left, elapsed: l.elapsed };
  if (g && !run.cachesDone) return { percent: g.Percent >= 0 ? g.Percent : null, text: [g.What, g.Status].filter(Boolean).join(' · '), left: g.Left >= 0 ? g.Left : null };
  if (run.cachesDone || (!run.preload && l)) return null;
  return { percent: null, text: tr(run.preload ? 'Making the caches, without the game' : 'Starting the game') };
}

const updateWord = () => (updRun.engine ? 'Building' : careGoing === 'back' ? 'Going back' : 'Updating');
function updatePercent() {
  const st = updRun && updRun.state;
  if (!st || !st.steps) return null;
  const in1 = st.total > 0 ? Math.min(1, st.done / st.total) : 0;
  return Math.round(100 * (Math.max(0, (st.step || 1) - 1) + in1) / st.steps);
}

// The last game ended badly: in words, or null. (Closed with Stop, or put away: null.)
function crashWhy() {
  if (!last || last.seconds == null || last.preload || crashSeen === last.log) return null;
  if (last.why && last.why.title) return last.why;
  const gone = last.code === -2005270523 || last.code === 2289696773;
  if (last.code === 78) return { title: tr('This card has no ray tracing'), text: tr('The game needs DirectX ray tracing. It can start with ray tracing off: not tested.'), fix: [] };
  if (gone && nvHeapLow()) return { title: tr('The graphics driver stopped the game'), text: tr("On NVIDIA the first thing to try is the shader memory, still the driver's 512 MB: This PC sets it."), fix: [] };
  if (last.stoppedIn && !stopAsked) return { title: tr('The game did not open'), text: L(`It stopped at "${LAUNCH_WORDS[last.stoppedIn] || last.stoppedIn}". Details has its last lines.`, `Si è fermato a "${tr(LAUNCH_WORDS[last.stoppedIn] || last.stoppedIn)}". Dettagli ha le ultime righe.`), fix: [] };
  if (last.code && !stopAsked) return last.code === 1 ? { title: tr('The game was not started'), text: tr('Details says why.'), fix: [] }
    : { title: tr('The game closed by itself'), text: L(`After ${seconds(last.seconds)}, with code ${last.code}. Details has its last lines.`, `Dopo ${seconds(last.seconds)}, con codice ${last.code}. Dettagli ha le ultime righe.`), fix: [] };
  return null;
}

// { id, level, word, percent }: what Home, its slice and the state in every page's head say.
function homeNow() {
  const at = (id, level, word, percent) => ({ id, level, word, percent });
  if (!init) return at('wait', 'wait', tr('Opening'));
  if (!init.repo) return at('blocked', 'bad', tr('Not set up'));
  const p = preparing();
  if (p) return at('prep', 'run', p.percent == null ? tr('Preparing') : L(`Preparing ${Math.round(p.percent)}%`, `Preparo ${Math.round(p.percent)}%`), p.percent);
  if (run) {
    const m = Math.floor((Date.now() - run.since) / 60000);
    return at('play', 'run', run.preload ? tr('Ending') : m < 1 ? tr('In the game') : L(`In the game for ${m} min`, `In gioco da ${m} min`));
  }
  if (updRun) {
    const u = updatePercent();
    return at('updating', 'run', u == null ? tr(updateWord()) : updRun.engine ? L(`Building ${u}%`, `Compilo ${u}%`) : careGoing === 'back' ? L(`Going back ${u}%`, `Torno indietro ${u}%`) : L(`Updating ${u}%`, `Aggiorno ${u}%`), u);
  }
  const looking = !facts ? !factsError : factsAsked && !facts.exe;
  if (looking) return at('wait', 'wait', tr('Checking'));
  if (!facts) return at('unknown', 'warn', tr('Not checked'));
  if (facts.exe && facts.exe.level === 'bad') return at('missing', 'bad', tr('Game not found'));
  if (gameOpenElsewhere) return at('elsewhere', 'warn', tr('Game already open'));
  if (facts.blocked) return at('blocked', 'bad', tr('Not ready'));
  if (crashWhy()) return at('crash', 'bad', tr('Closed badly'));
  const n = statusTodo(statusRows());
  if (n) return at('todo', 'warn', n === 1 ? tr('One thing to look at') : L(`${n} things to look at`, `${n} da guardare`));
  if (updateAvailable()) return at('update', 'news', tr('Update ready'));
  return at('ready', 'ok', tr('Ready to play'));
}

const NOW_COLOR = { ok: 'var(--ok)', warn: 'var(--warn)', bad: 'var(--bad)', run: 'var(--accent)', news: 'var(--accent)', wait: 'var(--mute)' };
function pillInside(now, home) {
  // On Home the slice and the button say how far already: here, since when.
  if (home && now.id === 'prep') return [slice(16, now.percent), h('span', null, L(`Started at ${clock(run.since)}`, `Avviato alle ${clock(run.since)}`))];
  return [now.id === 'prep' || now.id === 'updating' || now.id === 'wait' ? slice(16, now.percent) : h('span', { class: 'dot', style: 'background:' + NOW_COLOR[now.level] }), h('span', null, now.word)];
}
// In the head of every page but Home (which says it large): the state, and the way back.
function statePill() {
  return h('button', { class: 'pill', id: 'state-pill', title: 'Back to Home', onclick: () => go('home') }, pillInside(homeNow()));
}
// The words that change by themselves (minutes, percentages), with nothing else drawn again.
function pillsAgain() {
  const p = document.getElementById('state-pill') || document.getElementById('home-pill');
  if (p) p.replaceChildren(...pillInside(homeNow(), p.id === 'home-pill'));
}
setInterval(() => { if (run) pillsAgain(); }, 15000);

// ---------------------------------------------------------------------------------------------
// The one big button: its words say what a click does. { word, sub, off, percent, stop, click, id }
function startState(now) {
  const off = (word, percent) => ({ word, off: true, percent });
  const row = id => statusRows().find(r => r.id === id && (r.level === 'bad' || r.level === 'warn'));
  if (now.id === 'prep') return off(tr('Preparing'), now.percent);
  if (run) return { word: stopArmed ? tr('Sure?') : tr('Stop'), sub: stopArmed ? tr('Press again to close the game') : null, stop: true, click: stopClick };
  if (updRun) return off(tr(updateWord()), now.percent);
  if (init && !init.repo) return off(tr('Not ready'));
  if (now.id === 'wait') return off(tr('One moment'));
  if (startPending) return off(tr('Starting'));
  if (now.id === 'missing') return { word: tr('Find the game'), click: () => post('pick\nExe\n' + (S.Exe || (facts.exe && facts.exe.path) || '')), icon: 'search' };
  if (now.id === 'elsewhere') return off(tr('Already open'));
  if (ffxGet && ffxGet.busy || dlssGet && dlssGet.busy || anrGet && anrGet.busy || anyGetting()) return off(tr('Downloading'));
  if (facts && !facts.built && S.Build !== 'diag') return { word: tr(init.readyMade ? 'Repair' : 'Build it'), click: buildEngine, icon: 'engine' };
  // Without this one the engine cannot start at all: got first, Play after.
  if (row('vcruntime')) return { word: tr('Download'), sub: tr('What the game needs to start'), click: () => getThing('vcruntime'), icon: 'update' };
  if (facts && facts.blocked) return off(tr('Not ready'));
  if (emptying) return off(tr('One moment'));
  if (planBusy) {
    const t = planProg && planProg.lastFiles > 0 ? Math.min(99, planProg.files * 100 / planProg.lastFiles) : null;
    return off(tr('One moment'), t);
  }
  return { word: tr(now.id === 'crash' ? 'Try again' : 'Play'), click: startClick, icon: 'play' };
}

function startButton(now) {
  const s = startState(now);
  const pct = s.percent == null ? null : Math.round(s.percent);
  return h('button', { class: 'press' + (s.stop ? ' stop' + (stopArmed ? ' armed' : '') : '') + (s.off ? ' off' : ''), id: 'start', disabled: !!s.off, onclick: s.click || null,
    role: pct == null ? null : 'progressbar', 'aria-valuenow': pct },
    pct == null ? null : h('span', { class: 'fill', style: `width:${pct}%` }),
    s.off ? null : s.stop ? svgNode('<svg class="glyph" viewBox="0 0 24 24" aria-hidden="true"><rect x="5" y="5" width="14" height="14" rx="2.5"/></svg>')
      : s.icon === 'play' ? svgNode('<svg class="glyph" viewBox="0 0 24 24" aria-hidden="true"><path d="M7 4.2l12.4 7.800L7 19.800z"/></svg>') : icon(s.icon),
    h('span', { class: 'say2' }, h('b', null, s.word), s.sub ? h('small', null, s.sub) : null));
}

// Stop asks twice. A double click on Play must not reach it, and one on Stop must not answer for itself.
let stopArmedAt = 0;
function stopClick() {
  const t = Date.now();
  if (t - runSince < 1200) return;
  if (!stopArmed) {
    stopArmed = true;
    stopArmedAt = t;
    clearTimeout(stopTimer);
    stopTimer = setTimeout(() => { stopArmed = false; render(); }, 4000);
    render();
    return;
  }
  if (t - stopArmedAt < 600) return;
  stopArmed = false;
  stopAsked = true;
  clearTimeout(stopTimer);
  post('stop');
  render();
}

// ---------------------------------------------------------------------------------------------
// Home
const HOME_HEAD = {
  wait: ['One moment.', 'Looking for the game and at this PC.'],
  unknown: ['Not checked.', 'This PC could not be looked at. Play still checks everything itself.'],
  missing: ["Where's the game?", ''],
  elsewhere: ['Already open.', 'The game is running, started before this window. Close it, then press Play.'],
  blocked: ['Not yet.', ''],
  todo: ['Almost ripe.', ''],
  update: ['Fresh batch in.', ''],
  updating: ['Restocking.', ''],
  ready: ['Ripe and ready.', ''],
  prep: ['Squeezing.', ''],
  play: ['Enjoy.', ''],
  crash: ['That went sour.', ''],
};

// What a start would do now, in one sentence, its values in bold.
function startsWith() {
  const v = [];
  const size = k => { const o = offered(k).find(x => x[0] === S[k]); const m = o && /(\d{3,5}x\d{3,5})/.exec(o[1]); return m ? m[1] : /^\d+x\d+$/.test(S[k]) ? S[k] : S[k] === 'title' ? '3840x2160' : ''; };
  const out = size('Output');
  if (out) v.push(out);
  const fsr = (SPEC.options.Fsr || []).find(o => o[0] === S.Fsr);
  if (fsr) v.push(S.Fsr === 'off' ? tr("the game's own upscaler") : (dlssUsed() ? 'DLSS ' : 'FSR ') + tr({ auto: 'automatic', native: 'at full size', quality: 'Quality', balanced: 'Balanced', performance: 'Performance' }[S.Fsr] || S.Fsr));
  if (/^\d+$/.test(S.FrameRate)) v.push(L(`up to ${S.FrameRate} fps`, `fino a ${S.FrameRate} fps`));
  else if (S.FrameRate === 'unlimited') v.push(tr('no fps limit'));
  if (S.FrameGen && S.FrameGen !== 'off') v.push(tr('frame generation'));
  const sh = planBusy ? null : plan ? (plan.level === 'ok' ? tr('shaders ready') : tr('shaders still to make')) : null;
  if (sh) v.push(sh);
  if (memoryHere()) v.push(L(`about ${gb1(cardMemory.peakMb)} GB of video memory`, `circa ${gb1(cardMemory.peakMb)} GB di memoria video`));
  if (!v.length) return null;
  return h('p', { class: 'lead', id: 'starts-with' }, tr('Play starts it at') + ' ', v.map((x, i) => [i ? (i === v.length - 1 ? ' ' + tr('and') + ' ' : ', ') : '', h('b', null, x)]), '.');
}
const gb1 = mb => { const g = mb / 1024; return (g >= 100 ? Math.round(g) : g.toFixed(1)).toString().replace('.', LANG === 'it' ? ',' : '.'); };
// The memory measured is worth saying before a start only for the picture it was measured with.
function memoryHere() {
  const c = cardMemory;
  if (!c || !(c.peakMb > 0)) return false;
  const s = c.settings || {}, same = (a, b) => a == null || String(a).toLowerCase() === String(b).toLowerCase();
  return same(s.Upscaler, S.Fsr) && same(s.Resolution, S.Output) && same(s.TextureDetail, S.TextureDetail);
}

const big = (label, onclick, o) => h('button', Object.assign({ class: 'side', onclick }, o || {}), label);

function renderHome() {
  const now = homeNow();
  const p = preparing();
  const [head, plainLead] = HOME_HEAD[now.id] || HOME_HEAD.ready;
  const rows = facts && !run ? statusRows().filter(r => ['bad', 'warn', 'news'].includes(r.level)).sort((a, b) => STATUS_ORDER[a.level] - STATUS_ORDER[b.level]) : [];
  let lead = plainLead ? h('p', { class: 'lead' }, plainLead) : null;
  let strip = null;
  const acts = [];
  const quick = () => big('Quick settings', () => openSheet('quick'), { id: 'home-quick', 'aria-expanded': String(sheet === 'quick') });

  if (now.id === 'missing') {
    const g = rows.find(r => r.id === 'game');
    lead = h('p', { class: 'lead' }, (g && g.info) || 'It was not found on this PC. Show the launcher where its .exe is.');
    for (const a of ((g && g.acts) || []).slice(1)) acts.push(big(a.label, a.onclick, { id: a.id, disabled: !!a.disabled, title: a.title || null }));
  } else if (now.id === 'prep') {
    lead = h('p', { class: 'lead', id: 'launch' }, h('b', null, p.text || tr('Starting the game')), p.left != null ? [h('br'), L(`About ${seconds(p.left)} left.`, `Circa ${seconds(p.left)} ancora.`)]
      : p.percent == null && p.step ? [h('br'), L(`Step ${p.step} of ${p.of}. The first start here has no time to go by.`, `Passo ${p.step} di ${p.of}. Al primo avvio non c'è un tempo su cui contare.`)] : null);
    acts.push(big(stopArmed ? 'Sure? Press again' : 'Stop', stopClick, { id: 'stop', class: 'side' + (stopArmed ? ' armed' : '') }));
  } else if (now.id === 'play') {
    lead = h('p', { class: 'lead' }, L(`Started at ${clock(run.since)}. In the game, `, `Avviato alle ${clock(run.since)}. Nel gioco, `), h('kbd', null, 'F10'), tr('opens the menu and'), ' ', h('kbd', null, 'F9'), tr('shows how it runs.'),
      ' ', tr('What you change here counts from the next start.'));
    acts.push(big('Output', () => { outOpen = true; go('diagnostics'); }, { id: 'home-output' }));
  } else if (now.id === 'crash') {
    const w = crashWhy();
    lead = h('p', { class: 'lead selectable', id: 'last-failed' }, h('b', null, w.title), h('br'), w.text);
    for (const f of (w.fix || []).slice(0, 2)) acts.push(big(f.label, () => careDo(f.do)));
    if (last.code === 78 && S.NoRayTracing !== 'auto') acts.push(big('Turn ray tracing off', () => setChoice('NoRayTracing', 'auto'), { id: 'fix-nort' }));
    acts.push(big('Details', () => openSheet('match'), { id: 'last-output' }), big('Hide', crashAway, { id: 'crash-hide', class: 'side quiet' }));
  } else if (now.id === 'update') {
    const u = upd;
    lead = h('p', { class: 'lead' }, u.state === 'rebuild' ? 'The files are newer than this launcher: build it again to use them.' : [h('b', null, u.latestShort || tr('A new version')), ' ', L(u.count === 1 ? 'is out, with 1 change.' : `is out, with ${u.count} changes.`, u.count === 1 ? 'è uscita, con 1 novità.' : `è uscita, con ${u.count} novità.`), ' ', tr('Your saves and settings stay.')]);
    acts.push(big(u.state === 'rebuild' ? 'Build it' : 'Update', askUpdate, { id: 'update-home-now', class: 'side loud', disabled: !u.canUpdate, title: u.canUpdate ? null : 'The Update tab says what is missing' }),
      big("What's new", () => go('updates'), { id: 'update-home-news' }), quick());
  } else if (now.id === 'updating') {
    const st = (updRun && updRun.state) || {};
    lead = h('p', { class: 'lead' }, h('b', null, st.title || (updRun.engine ? 'Making the engine' : careGoing === 'back' ? 'Putting the version before back' : 'Getting the new version')), h('br'), 'You can play as soon as it is done. If a step fails, the version you had stays.');
  } else {
    if (now.id === 'blocked') lead = h('p', { class: 'lead' }, init && !init.repo ? 'The launcher was moved out of its folder. Start it from the folder it came in.' : L(`Play waits for ${facts.blocked}.`, `Gioca aspetta: ${tr(facts.blocked)}.`));
    if (now.id === 'ready' || now.id === 'todo') lead = busyWhy() ? h('p', { class: 'lead' }, busyWhy()) : startsWith();
    acts.push(quick());
  }
  // The gravest thing to look at stays open here with its action; the others are behind a number.
  if (['todo', 'blocked', 'unknown'].includes(now.id) && rows.length) {
    const r = rows[0], more = rows.length - 1;
    strip = h('div', { class: 'strip ' + r.level, id: 'worst' },
      h('div', { class: 't' }, h('b', null, tr(r.name) + ': ' + tr(r.state)), h('span', { class: 'selectable', title: r.title || r.info || null, 'data-cut': 'ok' }, upper(r.info))),
      h('div', { class: 'a' }, (r.acts || []).filter(a => !a.only).slice(0, 1).map(statusAct), r.node || null,
        more ? h('button', { class: 'act more1', id: 'worst-more', title: 'The other things to look at', onclick: () => openSheet('checks') }, '+' + more) : null));
  }

  const said = !run && now.id !== 'prep' ? newsPill() : null;
  const mood = { missing: 'dry', blocked: 'dry', wait: 'dry', unknown: 'dry', crash: 'sour' }[now.id] || 'full';
  const measured = now.id === 'prep' || now.id === 'updating';
  const pct = measured ? (now.percent != null ? now.percent : p && p.step ? 100 * (p.step - 1) / p.of : 0) : null;
  const hero = h('div', { class: 'hero is-' + now.id, id: 'hero' }, h('i', { class: 'light' }),
    h('div', { class: 'stage', 'data-cut': 'ok' }, bigSlice(mood, pct), h('div', { class: 'heart', 'aria-hidden': 'true' }, measured
      ? h('span', { class: 'count' }, now.percent != null ? [String(Math.round(now.percent)), h('small', null, '%')] : p && p.step ? [String(p.step), h('small', null, '/' + p.of)] : logo())
      : logo())),
    h('div', { class: 'words' },
      h('div', { class: 'top' }, h('span', { class: 'pill flat', id: 'home-pill' }, pillInside(now, true)), said),
      h('h1', { class: tr(head).split(' ').some(w => w.length > 11) ? 'long' : null }, head), lead, strip,
      h('div', { class: 'acts' }, startButton(now), acts)));
  return h('div', { class: 'home' + (now.id === 'prep' ? ' folded' : '') }, hero,
    now.id === 'prep' ? null : h('div', { class: 'tiles', id: 'tiles' }, firstTime() ? guideTiles() : homeTiles()),
    sheet ? renderSheet() : null);
}

// What is new after an update: one small line on the card, until it is put away or a game is played.
function newsPill() {
  const v = newsHead();
  if (!v || newsSeen === v.head) return null;
  const name = splitHead(v.head)[1];
  return h('span', { class: 'pill news', id: 'news-home' }, h('button', { id: 'news-all', title: (v.items || []).slice(0, 3).map(notePlain).join('\n'), onclick: () => go('updates') }, L(`New in ${name}`, `Novità di ${name}`)),
    h('button', { class: 'x', id: 'news-hide', 'aria-label': 'Hide', onclick: () => { newsSeenNow(); render(); } }, '\u2715'));
}

// ---------------------------------------------------------------------------------------------
const upper = s => { const t = tr(s || ''); return t.charAt(0).toUpperCase() + t.slice(1); };
// The four tiles: each says one thing at a glance and opens the rest.
function tile(o) {
  return h('button', { class: 'tile4 ' + (o.class || ''), id: o.id, title: o.title || null, onclick: o.click },
    h('span', { class: 'k' }, o.k), h('span', { class: 'v' }, o.v), h('span', { class: 's', 'data-cut': 'ok' }, o.s), o.foot ? h('span', { class: 'f' }, o.foot) : null, o.art || null);
}
const mark = (level, text) => [h('span', { class: 'dot', style: 'background:' + NOW_COLOR[level] }), h('span', { 'data-cut': 'ok' }, text)];

function homeTiles() {
  const parts = pcParts(), by = id => (parts.find(x => x.id === id) || {}).text || '';
  const rows = facts ? statusRows() : [], todo = statusTodo(rows), fine = rows.filter(r => r.level === 'ok').length;
  const card = by('gpu').replace(/ · \d+ GB$/, '').replace(/^(Radeon|GeForce)( \(TM\))? /, '');
  const pc = tile({ id: 'tile-pc', k: 'This PC', v: card || (facts && facts.pc && (facts.pc.cards || [])[0]) || '\u2013',
    s: [by('cpu'), by('ram') ? by('ram') + ' RAM' : ''].filter(Boolean).join(', '), title: pcTiers() || null,
    // While the game runs half of the checks rest: nothing is said of them.
    foot: run ? null : !facts ? mark('wait', tr('Checking')) : todo ? mark('warn', todo === 1 ? tr('One thing to look at') : L(`${todo} things to look at`, `${todo} da guardare`)) : mark('ok', L(`${fine} checks, all fine`, `${fine} controlli, tutto bene`)),
    click: () => openSheet('checks') });

  const r = last && last.report, num1 = t => { const m = String(t == null ? '' : t).match(/^([\d.]+)/); return m ? parseFloat(m[1]) : null; };
  const avg = r ? (r.fpsMean != null ? Number(r.fpsMean) : num1(r.fps)) : null, low = r ? num1(r.low) : null;
  const series = r && Array.isArray(r.series) ? r.series.map(Number).filter(v => isFinite(v) && v > 0) : [];
  const match = tile({ id: 'tile-match', class: 'match', k: 'Last match', v: avg != null ? [String(Math.round(avg)), h('small', null, ' fps')] : last ? tr('No numbers') : tr('None yet'),
    s: avg != null ? (low != null ? L(`${Math.round(low)} at its lowest`, `${Math.round(low)} nel punto più basso`) : '') : last ? tr('Too short to measure.') : tr('Its frame rate lands here when you close the game.'),
    art: series.length > 1 ? sparkline(series) : null, click: () => openSheet('match') });

  const c = cardMemory, total = c && c.budgetMb > 0 ? c.budgetMb : init && init.pc && init.pc.cardMB, used = c && c.peakMb > 0 ? c.peakMb : null;
  const memory = tile({ id: 'tile-memory', class: 'memory', k: 'Video memory', v: used ? [gb1(used), h('small', null, ' GB')] : total ? [String(Math.round(total / 1024)), h('small', null, ' GB')] : '\u2013',
    s: used && total ? L(`of ${gb1(total)} at the peak`, `su ${gb1(total)} al massimo`) : tr('The next match says how much it uses.'),
    art: h('span', { class: 'gauge' }, slice(76, used && total ? 100 * used / total : 0)), click: () => go('graphics') });

  const sv = saves && saves.mine, list = sv && Array.isArray(sv.saves) ? sv.saves : [], top = newestSave(list);
  const other = !list.length && saves && Array.isArray(saves.others) && saves.others.some(o => Array.isArray(o.saves) && o.saves.length);
  const mine = tile({ id: 'tile-saves', class: 'saves', k: top ? 'Continue from' : 'Saves', v: top ? saveName(top) : other ? tr('In another folder') : saves ? tr('A new game') : '\u2013',
    s: top ? tr(slotText(top)) + ', ' + dateText(top.when).replace(/ ·\s*/, ', ') : other ? tr('The next start would not see them.') : tr('Nothing saved yet.'),
    foot: list.length ? (S.AutoBackup === 'off' ? mark('warn', tr('Backup off')) : mark('ok', tr('Copied before each start'))) : null, click: () => go('saves') });
  return [pc, match, memory, mine];
}

// The last match's frame rate along the foot of its tile.
function sparkline(v) {
  const W = 200, H = 40, top = Math.max(...v), bot = Math.min(...v) * 0.86, y = f => (H - 3 - (f - bot) / Math.max(1, top - bot) * (H - 8)).toFixed(1);
  const pts = v.map((f, i) => (i * W / (v.length - 1)).toFixed(1) + ' ' + y(f)).join('L');
  return svgNode(`<svg class="spark" viewBox="0 0 ${W} ${H}" preserveAspectRatio="none" aria-hidden="true"><path class="under" d="M0 ${H}L${pts}L${W} ${H}Z"/><path class="line" d="M${pts}" vector-effect="non-scaling-stroke"/></svg>`);
}

// The first time on this PC: the same four places are the four steps to the first match.
function firstTime() { return !last && !measuredOnce && !run && !!(init && init.repo); }
function guideTiles() {
  const rows = facts ? statusRows() : [], need = ids => rows.filter(r => ids.includes(r.id) && (r.level === 'bad' || r.level === 'warn'));
  const files = need(['engine', 'ffx', 'agility', 'vcruntime']), sv = saves && saves.mine, own = sv && Array.isArray(sv.saves) ? sv.saves.length : 0;
  const other = !own && saves && Array.isArray(saves.others) && saves.others.some(o => Array.isArray(o.saves) && o.saves.length);
  const found = !!(facts && facts.exe && facts.exe.path && facts.exe.level !== 'bad');
  const steps = [
    { k: 'The game', ok: found, v: found ? tr('Found') : tr(facts ? 'Not found yet' : 'Looking'), s: found ? tr('Its folder is known.') : tr('Show the launcher its .exe.'), click: () => (found ? openSheet('checks') : post('pick\nExe\n' + (S.Exe || ''))) },
    { k: 'Its files', ok: !!facts && !files.length, v: !facts ? tr('Next') : files.length ? L(`${files.length} missing`, files.length === 1 ? 'Ne manca 1' : `Ne mancano ${files.length}`) : tr('All here'),
      s: files.length ? files.map(f => tr(f.name)).join(', ') : tr('Nothing to download.'), click: () => openSheet('checks') },
    { k: 'Your saves', ok: !!saves && !other, v: own ? L(`${own} found`, `${own} trovati`) : other ? tr('In another folder') : saves ? tr('A new game') : tr('Next'), s: !saves ? tr('Looked for in a moment.') : other ? tr('Bring them here to carry on.') : own ? tr('The game carries on from there.') : tr('Nothing to bring along.'), click: () => go('saves') },
    { k: 'Shaders', ok: !!(plan && plan.level === 'ok'), v: plan && plan.level === 'ok' ? tr('Ready') : tr('At the first start'), s: plan && plan.level === 'ok' ? tr('No waiting at the menu.') : tr('Made once, at the menu. About half an hour.'), click: () => openSheet('checks') },
  ];
  const at = steps.findIndex(x => !x.ok);
  return steps.map((x, i) => tile({ id: 'step-' + (i + 1), class: 'step' + (x.ok ? ' done' : i === at ? ' now' : ' later'), k: `${i + 1}. ` + tr(x.k), v: x.v, s: x.s,
    art: h('span', { class: 'gauge' }, x.ok ? h('span', { class: 'tick' }, icon('check')) : slice(44, i === at ? at * 25 : 0)), click: x.click }));
}

// ---------------------------------------------------------------------------------------------
// Home's drawer, over the slice: the quick settings, the checks, or the last match. One at a time.
let sheet = null;         // 'quick', 'checks', 'match'
let sheetAt = 0;
let sheetFrom = null;
function openSheet(what) {
  sheetFrom = document.activeElement && document.activeElement.id;
  sheet = sheet === what ? null : what;
  sheetAt = performance.now();
  render();
  const x = document.getElementById('sheet-close');
  if (x && (padOn || document.body.classList.contains('keys'))) x.focus({ preventScroll: true });
}
function closeSheet() {
  if (!sheet || page !== 'home') return false;
  sheet = null;
  propOpen = false;
  render();
  const back = sheetFrom && document.getElementById(sheetFrom);
  if (back) back.focus({ preventScroll: true });
  return true;
}
document.addEventListener('keydown', e => { if (e.key === 'Escape' && !modal && !padPicker) closeSheet(); });
document.addEventListener('pointerdown', e => {
  if (sheet && page === 'home' && !modal && !padPicker && e.target.closest('#main') && !e.target.closest('.sheet') && !e.target.closest('button')) closeSheet();
});

function renderSheet() {
  const [title, body] = sheet === 'quick' ? ['Quick settings', quickBody] : sheet === 'checks' ? ['This PC', checksBody] : ['Last match', matchBody];
  const gone = Math.round(performance.now() - sheetAt);
  return h('aside', { class: 'sheet' + (gone < 260 ? ' in' : ''), id: 'sheet', style: gone < 260 ? `--gone:-${gone}ms` : null, 'aria-label': tr(title) },
    h('div', { class: 'sheethead' }, h('h2', null, title), h('button', { class: 'x', id: 'sheet-close', 'aria-label': 'Close', onclick: closeSheet }, '\u2715')),
    h('div', { class: 'sheetbody', 'data-scroll': 'sheet-' + sheet }, body()));
}

function quickBody() {
  const pickList = quickEdit ? h('div', { class: 'picks' }, QUICK_CAN.map(k => {
    const on = quickKeys.includes(k);
    return h('button', { class: 'chip', 'aria-pressed': String(on), disabled: !on && quickKeys.length >= 6, onclick: () => setQuick(on ? quickKeys.filter(x => x !== k) : [...quickKeys, k]) }, (on ? '\u2713 ' : '+ ') + tr(nameOf(k)));
  })) : null;
  return [run ? h('div', { class: 'note' }, 'What you change here counts from the next start.') : null, presetBlock(),
    propOpen ? null : h('div', { class: 'cardhead' }, h('span', { class: 'lbl' }, 'Your settings'), h('button', { class: 'more', id: 'quick-edit', onclick: () => { quickEdit = !quickEdit; render(); } }, quickEdit ? 'Done' : 'Choose which')),
    propOpen ? null : pickList,
    propOpen ? null : h('div', { class: 'summary' }, QUICK.map(([label, k]) => homeChoice(tr(label), k))),
    propOpen ? null : otherChoicesLine()];
}

function checksBody() {
  const parts = pcParts();
  return [parts.length ? h('div', { class: 'pclist' }, parts.map(x => h('div', null, h('span', { class: 'k' }, x.what), h('span', { class: 'selectable' }, h('b', null, x.text), x.sub.filter(Boolean).length ? ' ' + x.sub.filter(Boolean).map(tr).join(', ') : '')))) : null,
    facts || run ? statusCard(statusRows()) : h('div', { class: 'note' }, lookingText()),
    factsError && facts ? h('div', { class: 'note', style: 'color:var(--warn)' }, tr('Not checked again') + ': ' + factsError) : null,
    h('div', { class: 'btnrow' }, h('button', { class: 'ghost', id: 'checks-system', onclick: () => go('system') }, 'All about this PC'))];
}

function matchBody() {
  const out1 = h('button', { class: 'ghost', id: 'match-output', onclick: () => { outOpen = true; go('diagnostics'); } }, 'Open the log');
  if (!last) return [h('p', { class: 'lead' }, 'No match yet. When you close the game, its frame rate, its slowest moments and its errors are told here.'), h('div', { class: 'btnrow' }, h('button', { class: 'ghost', onclick: () => post('open\nlogs') }, 'Logs folder'))];
  const w = crashWhy();
  const sub = last.seconds != null ? L(`${last.preload ? 'Preload' : 'Match'} of ${seconds(last.seconds)}`, `${last.preload ? 'Preparazione' : 'Partita'} di ${seconds(last.seconds)}`) + (last.code ? L(`, exit code ${last.code}`, `, codice ${last.code}`) : '') : (last.log || '').split(/[\\/]/).pop();
  const tail = Array.isArray(last.tail) ? last.tail : [];
  return [h('div', { class: 'note', title: last.log || null }, sub), w ? h('div', { class: 'strip bad' }, h('div', { class: 't' }, h('b', null, w.title), h('span', { class: 'whole selectable' }, w.text))) : null,
    last.report && !last.stoppedIn ? reportView(last.report) : null,
    (w || !last.report || last.stoppedIn) && tail.length ? h('div', { class: 'tail selectable', 'data-scroll': 'tail' }, plain(tail.slice(-12).join('\n'))) : null,
    h('div', { class: 'btnrow' }, out1, h('button', { class: 'ghost', id: 'match-problem', onclick: problem }, 'Report a problem'))];
}

// ---------------------------------------------------------------------------------------------
// What every page has: Report a problem in the side bar, what a game under way changes.
ICONS.flag = '<path d="M5 21V4M5 4c4-2.500 8 2.500 13 0v10c-5 2.500-9-2.500-13 0"/>';
function problemButton() { return h('button', { class: 'nav', id: 'nav-problem', title: 'Report a problem', onclick: problem }, icon('flag'), 'Problem'); }

function runBanner() {
  if (!run && !gameOpenElsewhere) return null;
  const text = run && run.preload ? 'The caches are being made without the game: what you change here counts from the next start.'
    : 'The game is open: what you change here counts from the next start. To change it now, press F10 in the game.';
  return h('div', { class: 'banner', id: 'run-banner' }, h('span', { style: 'flex:1;min-width:0' }, text),
    page !== 'diagnostics' && run ? h('button', { class: 'ghost small', onclick: () => { outOpen = true; go('diagnostics'); } }, 'Output') : null);
}

// A box over the page with nodes in it, drawn again whenever the page is.
function dialog(o) {
  if (!o) { if (modal && modal.kind === 'node') closeModal(); return; }
  modal = Object.assign({ kind: 'node' }, o);
  renderModal();
}
function dialogBox(m) {
  return h('div', { class: 'box' + (m.wide ? ' wide' : ''), role: 'dialog', 'aria-modal': 'true', 'aria-label': m.title ? tr(m.title) : null },
    h('div', { class: 'boxhead' }, h('h2', null, m.title || ''), h('button', { class: 'x', id: 'modal-no', 'aria-label': 'Close', onclick: () => closeModal() }, '\u2715')),
    m.note ? h('div', { class: 'note' }, m.note) : null,
    h('div', { class: 'boxbody', 'data-scroll': 'dialog' }, m.body ? m.body() : null),
    m.foot ? h('div', { class: 'btnrow boxfoot' }, m.foot()) : null);
}

// Report a problem, from any page: the log pack, made on the Desktop; sending it stays with the player.
function problem() {
  dialog({ title: 'Report a problem',
    body: () => {
      const p = logPack;
      return [h('p', { class: 'lead' }, "One zip on your Desktop with the last game's log, frame times and report. Your user name, your PC's name and your folders are taken out first, and your saves are never in it."),
        h('p', { class: 'lead' }, 'Nothing is sent by itself: attach it to your report and say what you saw.'),
        h('p', { class: 'lead' }, 'Seen something odd while you play? ', h('kbd', null, 'Ctrl+F12'), 'in the game makes the pack at that moment.'),
        run ? h('div', { class: 'strip warn' }, h('div', { class: 't' }, h('b', null, 'Close the game first'), h('span', { class: 'whole' }, 'Its log is still being written.'))) : null,
        p && p.busy ? h('div', { class: 'waitline' }, slice(34), h('span', null, 'Packing it…')) : null,
        p && p.ok ? h('div', { class: 'strip ok', id: 'problem-ready' }, h('div', { class: 't' }, h('b', null, 'Ready on the Desktop'), h('span', { class: 'whole selectable' }, `${p.path} (${p.kb} KB)`))) : null,
        p && !p.ok && p.text ? h('div', { class: 'strip bad' }, h('div', { class: 't' }, h('b', null, 'Not made'), h('span', { class: 'whole selectable' }, p.text))) : null];
    },
    // care.js may add its own (what is in the pack, before it is made).
    foot: () => [typeof problemExtra === 'function' ? problemExtra() : null,
      h('button', { class: 'primary', id: 'problem-pack', disabled: !!run || !!(logPack && logPack.busy), onclick: () => { logPack = { busy: true }; render(); post('logPack'); } }, logPack && logPack.ok ? 'Make it again' : 'Make the pack')] });
}

// Settings › This window: the launcher's own movement.
function effectsRow() {
  return h('div', { class: 'row' }, h('div', { class: 'what' }, h('div', { class: 'name' }, 'Movement'),
    h('div', { class: 'note' }, 'Automatic turns it off on a PC that cannot keep up with it. While the game runs nothing here ever moves.'),
    effects === 'auto' && lite ? h('div', { class: 'note', style: 'color:var(--warn)' }, 'Now off: this window was drawing slowly.') : null),
    h('div', { class: 'ctl' }, h('div', { class: 'seg', role: 'radiogroup', 'aria-label': tr('Movement') }, [['auto', 'Automatic'], ['full', 'On'], ['less', 'Off']].map(([v, label]) =>
      h('button', { class: effects === v ? 'on' : null, id: 'effects-' + v, role: 'radio', 'aria-checked': String(effects === v), onclick: () => setEffects(v) }, label)))));
}

// ---------------------------------------------------------------------------------------------
// The long works, in a strip under every page: what this page starts, and the program's `job`s.
const jobsSeen = new Map();   // id -> the last `job` of it
function jobList() {
  const out = [], home = page === 'home', add = (id, name, percent, text) => { if (!jobsSeen.has(id)) out.push({ id, name, percent, text }); };
  if (!home) {
    const p = preparing();
    if (p) add('run', tr('Preparing the game'), p.percent, p.text);
    if (updRun) add('update', tr(updRun.engine ? 'Making the engine' : updateWord()), updatePercent(), updRun.state && updRun.state.title);
    if (planBusy) add('plan', tr('Counting the shaders'), planProg && planProg.lastFiles > 0 ? Math.min(99, planProg.files * 100 / planProg.lastFiles) : null, planProg ? num(planProg.files) : '');
  }
  if (ffxGet && ffxGet.busy) add('ffx', tr('AMD FSR files'), null, ffxGet.text);
  if (dlssGet && dlssGet.busy) add('dlss', 'NVIDIA DLSS', null, dlssGet.text);
  if (anrGet && anrGet.busy) add('anr', tr("Apex's frame generation"), null, anrGet.text);
  for (const [k, g] of Object.entries(got)) if (g && g.busy) add('get', k === 'agility' ? 'Agility SDK' : tr('Visual C++ runtime'), null, g.text);
  if (emptying) add('caches', tr('Emptying the caches'), null, '');
  if (logPack && logPack.busy) add('logPack', tr('Packing the logs'), null, '');
  for (const j of jobsSeen.values()) if (!(home && ['run', 'update'].includes(j.id))) out.push(j);
  return out;
}
function drawJobs() {
  const box = document.getElementById('jobs');
  if (!box || (init && init.setup)) return;
  const id = document.activeElement && document.activeElement.id;
  box.replaceChildren(...jobList().map(j => h('div', { class: 'job' + (j.done ? (j.ok ? ' ok' : ' bad') : '') },
    j.done ? h('span', { class: 'tick' }, j.ok ? icon('check') : '!') : slice(34, j.percent),
    h('div', { class: 't' }, h('b', null, tr(j.name), j.percent != null && !j.done ? ` ${Math.round(j.percent)}%` : ''), j.text ? h('span', { title: j.text, 'data-cut': 'ok' }, j.text) : null),
    j.canCancel && !j.done ? h('button', { class: 'ghost small', id: 'job-cancel-' + j.id, disabled: !!j.stopping, onclick: () => { j.stopping = true; post('cancel\n' + j.id); drawJobs(); } }, j.stopping ? 'Stopping…' : 'Cancel') : null,
    j.done ? h('button', { class: 'x', id: 'job-close-' + j.id, 'aria-label': 'Close', onclick: () => { jobsSeen.delete(j.id); drawJobs(); } }, '\u2715') : null)));
  if (id && id.startsWith('job-')) { const e = document.getElementById(id); if (e) e.focus({ preventScroll: true }); }
}

// The program's messages this file answers, before the page's own (true: mine alone).
function homeMessage(m) {
  if (m.kind === 'job') {
    if (!m.id) return true;
    const before = jobsSeen.get(m.id);
    const j = { id: String(m.id), name: m.name || (before && before.name) || String(m.id), percent: typeof m.percent === 'number' ? m.percent : null, text: m.text || '', canCancel: !!m.canCancel, done: !!m.done, ok: !!m.ok, stopping: !m.done && !!(before && before.stopping) };
    jobsSeen.set(j.id, j);
    // Done and well: seen for a moment, then gone. Not well: stays until it is closed.
    if (j.done && j.ok) setTimeout(() => { if (jobsSeen.get(j.id) === j) { jobsSeen.delete(j.id); drawJobs(); } }, 5000);
    drawJobs();
    return true;
  }
  if (m.kind === 'cardMemory') { cardMemory = m.peakMb > 0 ? m : null; render(); return true; }
  if (m.kind === 'init') { cardMemory = m.cardMemory || null; if (m.shot) document.body.classList.add('shot'); riseEnd(); }
  if (m.kind === 'started') { runSince = Date.now(); stopAsked = false; sheet = null; }
  if (m.kind === 'progress' || m.kind === 'launch') Promise.resolve().then(() => { pillsAgain(); drawJobs(); });
  return false;
}

// ---------------------------------------------------------------------------------------------
// What moves: a choice slides from the old to the new, a page comes in from the side it is on, the ring
// follows the keyboard. Nothing while the game runs, for a photograph, with Windows' animations off.
const calm = matchMedia('(prefers-reduced-motion: reduce)');
let effects = store.getItem('hle-effects') || 'auto', lite = false; // lite: this opening's own measure
function setEffects(v) {
  effects = v;
  if (v === 'auto') lite = false;
  store.setItem('hle-effects', v);
  render();
  if (v === 'auto') watchPace();
}
function still() { return !!run || calm.matches || effects === 'less' || (effects === 'auto' && lite) || !!(init && init.shot); }

// How smoothly this window draws, once: forty frames a moment after it opened. Slower than 26 a second
// in half of them, and Automatic takes the movement away on this PC.
function watchPace() {
  let was = 0;
  const took = [];
  const step = t => {
    if (document.hidden || run || !document.hasFocus()) return;
    if (was) took.push(t - was);
    was = t;
    if (took.length < 40) { requestAnimationFrame(step); return; }
    took.sort((a, b) => a - b);
    if (took[20] > 38 && effects === 'auto' && !lite) { lite = true; render(); }
  };
  requestAnimationFrame(step);
}
setTimeout(() => { if (effects === 'auto' && !lite && !still()) watchPace(); }, 2500);

let cameAt = -1e9, cameFrom = 1;
function pageLeft(from, to) {
  const order = Object.keys(TABS);
  cameAt = performance.now();
  cameFrom = order.indexOf(to) >= order.indexOf(from) ? 1 : -1;
  sheet = null;
}

// Where each chosen thing was drawn last, by the name of its group.
const spots = new Map();
let spotsWas = new Map();
function chosenSpots() {
  const out = new Map();
  for (const e of document.querySelectorAll('.seg')) {
    const on = e.querySelector('button.on'), first = e.querySelector('button');
    if (on && first && first.id) out.set('seg ' + first.id, [on, on.offsetLeft, on.offsetTop, on.offsetWidth, on.offsetHeight]);
  }
  for (const e of document.querySelectorAll('.sw')) {
    const i = e.firstElementChild, id = e.id || (e.parentElement && e.parentElement.id);
    if (i && id) out.set('sw ' + id, [i, e.classList.contains('on') ? 18 : 0, 0, 0, 0]);
  }
  const nav = document.querySelector('.nav.on');
  if (nav) out.set('nav', [nav, 0, nav.offsetTop, 0, 0]);
  return out;
}
function beforeDraw() { spotsWas = still() ? new Map() : chosenSpots(); }

function afterDraw() {
  const stop = still(), t = performance.now(), main = document.getElementById('main');
  document.body.classList.toggle('still', stop);
  const gone = t - cameAt;
  main.classList.toggle('enter', !stop && gone < 480);
  main.style.setProperty('--gone', `-${Math.round(gone)}ms`);
  main.style.setProperty('--from', cameFrom * 18 + 'px');
  if (!stop) {
    for (const [name, [e, x, y, w, hh]] of chosenSpots()) {
      const was = spotsWas.get(name);
      if (was && (was[1] !== x || was[2] !== y)) spots.set(name, { x: was[1], y: was[2], w: was[3], h: was[4], t });
      const s = spots.get(name);
      if (!s) continue;
      if (t - s.t > 180) { spots.delete(name); continue; }
      e.style.setProperty('--fx', s.x - x + 'px');
      e.style.setProperty('--fy', s.y - y + 'px');
      if (w) { e.style.setProperty('--fw', s.w + 'px'); e.style.setProperty('--fh', s.h + 'px'); }
      e.style.setProperty('--gone', `-${Math.round(t - s.t)}ms`);
      e.classList.add('slid');
    }
  } else spots.clear();
  if (modal && modal.kind === 'node') {
    // Drawn again in its place, the focus where it was.
    const id = document.activeElement && document.activeElement.id;
    renderModal();
    const e = id && document.getElementById(id);
    if (e && !e.disabled) e.focus({ preventScroll: true });
  }
  drawJobs();
  ring();
}

// The ring: one for the whole window, round what the keyboard or a controller is on.
let ringOn = false;
function ring() {
  const r = document.getElementById('ring'), a = document.activeElement;
  if (!r) return;
  const show = !!a && a !== document.body && a.matches(':focus-visible') && !a.matches('input:not([type=range]),textarea,pre');
  document.body.classList.toggle('ringed', show);
  if (!show) { ringOn = false; return; }
  const b = a.getBoundingClientRect();
  if (!b.width) { document.body.classList.remove('ringed'); ringOn = false; return; }
  // The first time it appears where it is, with nothing to slide from.
  r.classList.toggle('jump', !ringOn);
  ringOn = true;
  r.style.transform = `translate(${b.left - 5}px,${b.top - 5}px)`;
  r.style.width = b.width + 10 + 'px';
  r.style.height = b.height + 10 + 'px';
  r.style.borderRadius = (parseFloat(getComputedStyle(a).borderTopLeftRadius) || 4) + 5 + 'px';
}
document.addEventListener('focusin', ring);
document.addEventListener('focusout', () => setTimeout(ring, 0));
document.addEventListener('scroll', () => { if (ringOn) { ringOn = false; ring(); } }, true);
window.addEventListener('resize', () => { ringOn = false; ring(); });
window.addEventListener('keydown', () => document.body.classList.add('keys'), true);
window.addEventListener('pointerdown', () => { document.body.classList.remove('keys'); setTimeout(ring, 0); }, true);

// The light under the pointer, on Home's card alone.
document.addEventListener('pointermove', e => {
  const c = document.getElementById('hero');
  if (!c || still() || !c.contains(e.target)) return;
  const b = c.getBoundingClientRect();
  document.getElementById('main').style.setProperty('--lx', Math.round(e.clientX - b.left) + 'px');
  document.getElementById('main').style.setProperty('--ly', Math.round(e.clientY - b.top) + 'px');
}, { passive: true });

// The logo while the window opens: half a second, and gone as soon as the page has what it shows.
let riseBox = null;
const riseAt = performance.now();
if (view && !calm.matches && effects !== 'less') {
  riseBox = h('div', { id: 'rise', 'aria-hidden': 'true' }, slice(168), logo(84));
  document.body.append(riseBox);
  setTimeout(riseEnd, 4000);
}
function riseEnd() {
  const box = riseBox;
  if (!box) return;
  riseBox = null;
  if (document.body.classList.contains('shot')) { box.remove(); return; }
  setTimeout(() => { box.classList.add('go'); setTimeout(() => box.remove(), 220); }, Math.max(0, 500 - (performance.now() - riseAt)));
}
