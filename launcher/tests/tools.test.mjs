// What building takes: Install-Citrone.cmd (its question, and the one file it gets by itself) and
// scripts/tools.ps1 (everything else) say the same, and README.md shows the installer as it is.
//   cd launcher; node --test tests/tools.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';

const read = f => readFileSync(new URL('../../' + f, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const cmd = read('Install-Citrone.cmd'), tools = read('scripts/tools.ps1');
const said = (text, re) => { const m = re.exec(text); assert.ok(m, 'not found: ' + re); return m[1]; };
const vars = Object.fromEntries([...tools.matchAll(/^\$(\w+) = '([^']*)'$/gm)].map(m => [m[1], m[2]]));
const full = t => t.replace(/\$(\w+)/g, (all, name) => vars[name] ?? all);
const files = [...said(tools, /\$toolsFiles = @\(\n([\s\S]*?)\n\)\n/).matchAll(/@\{ Of = '(\w+)';(?: Packing = '(\w+)';)? Name = ["']([^"']+)["']; Url = ["']([^"']+)["']\n\s+Bytes = (\d+); Sha = '([0-9A-F]{64})'/g)]
  .map(m => ({ of: m[1], packing: m[2], name: full(m[3]), url: full(m[4]), bytes: Number(m[5]), sha: m[6] }));
const folders = Object.fromEntries([...tools.matchAll(/^ {4}(\w+) +?= @\{ Name = '[^']+'; Whose = '[^']+'; Folder = '([^']+)'/gm)].map(m => [m[1], m[2]]));

test('every file has its maker\'s https address, its size and its SHA-256', () => {
  assert.equal(files.length, (tools.match(/@\{ Of = /g) || []).length);
  assert.equal(new Set(files.map(f => f.name)).size, files.length);
  for (const f of files) {
    assert.match(f.url, /^https:\/\/(github\.com\/git-for-windows|static\.rust-lang\.org|download\.visualstudio\.\w+\.com|api\.nuget\.org)\/[^\s$]+$/);
    assert.ok(f.url.endsWith('/' + f.name) || f.of === 'cpp', f.url);
    assert.match(f.name, /^[\w.-]+$/);
  }
});

test('the installer gets the same Git, and looks for the same folders', () => {
  const git = files.filter(f => f.of === 'git');
  assert.equal(git.length, 1);
  assert.equal(said(cmd, /^set "GITFILE=(.+)"$/m), git[0].url);
  assert.equal(said(cmd, /^set "GITSUM=(.+)"$/m), git[0].sha);
  assert.ok(git[0].name.includes(`-${folders.git.slice(4)}-`), folders.git);
  assert.deepEqual(Object.keys(folders).sort(), ['cpp', 'git', 'rust']);
  assert.equal(said(cmd, /^set "OWNGIT=(.+)"$/m), 'target\\tools\\' + folders.git);
  for (const [piece, name] of Object.entries({ rust: 'NO_RUST', cpp: 'NO_CPP' }))
    assert.ok(cmd.includes(`if exist "%DEST%\\target\\tools\\${folders[piece]}" set "${name}="`), folders[piece]);
});

test('the installer asks the launcher for the shortcut with an option that it has', () => {
  const option = said(cmd, /^start "" \/wait \/D "%DEST%" "%EXE%" -(\w+) desktop$/m);
  assert.ok(read('launcher/src/main.rs').includes(`"${option.toLowerCase()}" => a.shortcut = Some(value()?)`), option);
});

test('the installer names the sizes that are downloaded, and the terms', () => {
  const mb = (of, packing) => Math.round(files.filter(f => f.of === of && (!f.packing || f.packing === packing)).reduce((n, f) => n + f.bytes, 0) / 1048576);
  assert.match(cmd, new RegExp(`echo +Git +${mb('git')} MB +from `));
  assert.match(cmd, new RegExp(`echo +Rust +${mb('rust', 'xz')} MB +from rust-lang\\.org \\(${mb('rust', 'gz')} MB on Windows 10\\)`));
  assert.match(cmd, new RegExp(`echo +C\\+\\+ compiler and Windows SDK +${mb('cpp')} MB +from \\w+`));
  const terms = said(tools, /\$toolsTerms = @\((.+)\)/).match(/https:[^']+/g), page = read('launcher/src/window.rs');
  assert.equal(terms.length, 2);
  for (const t of terms) assert.ok(cmd.includes('echo     ' + t) && page.includes(`w!("${t}")`), t);
});

test('the C++ folder is named by the versions in it', () => {
  const [, vc, sdk] = /^cpp-([\d.]+)-(\d+)$/.exec(folders.cpp);
  assert.ok(vars.vcName.split('.VC.')[1].startsWith(vc + '.') && vars.toolsVc.includes(`\\${vc}.`), vc);
  assert.ok(vars.sdkVersion.startsWith(`10.0.${sdk}.`) && vars.toolsKit === `10.0.${sdk}.0`, sdk);
});

test('the installer and tools.ps1 look for this PC\'s own tools the same way', () => {
  assert.ok(cmd.includes(`\\toolchains\\${vars.rustFor}\\bin\\cargo.exe`));
  assert.equal(said(cmd, /vswhere\.exe" -products \* (-version \d+) /), said(tools, /-products \* (-version \d+) /));
  assert.equal(said(cmd, /GEQ "([\d.]+)"/), said(tools, /-lt \[version\]'([\d.]+)'/));
  const kit = said(tools, /\$not = @\(((?:'[^']+'(?:, )?)+)/).match(/[\w.]+(?=')/g);
  assert.deepEqual(kit, ['dxc.exe', 'rc.exe', 'kernel32.lib', 'd3d12.h']);
  for (const f of kit) assert.match(cmd, new RegExp(`GEQ .*\\\\${f}"`), f);
});

test('the Rust that is downloaded is the one the build asks for', () => {
  const pin = said(read('rust-toolchain.toml'), /^channel = "([\d.]+)"$/m);
  assert.equal(folders.rust, 'rust-' + pin);
  for (const f of files.filter(f => f.of === 'rust')) assert.ok(f.name.includes(`-${pin}-x86_64-pc-windows-msvc.tar.`), f.name);
});

test('README.md shows the whole installer, and its SHA-256', () => {
  // (Compared as true or false: a difference would print both files.)
  assert.ok(said(read('README.md'), /<!-- installer -->\n```bat\n([\s\S]*?)```\n<!-- \/installer -->/) === cmd, 'its copy of Install-Citrone.cmd is not the file');
  assert.equal(said(read('README.md'), /SHA-256 {2}([0-9a-f]{64})/), createHash('sha256').update(readFileSync(new URL('../../Install-Citrone.cmd', import.meta.url))).digest('hex'));
});

test('the version badge says this version', () => {
  assert.ok(read('docs/images/badge-version.svg').includes(`aria-label="version: ${read('VERSION').trim()}"`));
});
