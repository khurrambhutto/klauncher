(() => {
'use strict';
// A small model of klauncher's Balanced matching, for the demo only.
const apps = [
  ['Firefox', 'Web Browser', 'firefox'], ['Visual Studio Code', 'Text Editor'], ['Thunderbird', 'Mail Client', 'thunderbird', 'work mail'],
  ['GIMP', 'Image Editor', 'gimp'], ['Calculator', 'Arithmetic'], ['OBS Studio', 'Screen Recorder', 'obs'],
  ['Blender', '3D Modeler', 'blender'], ['Inkscape', 'Vector Graphics Editor', 'inkscape'], ['Krita', 'Digital Painting', 'krita'],
  ['VLC media player', 'Video Player', 'vlc'], ['Brave', 'Web Browser', 'brave'], ['LibreOffice Writer', 'Word Processor', 'writer'],
  ['LibreOffice Calc', 'Spreadsheet', 'calc'], ['Bitwarden', 'Password Manager', 'bitwarden'], ['Steam', 'Games', 'steam'], ['Signal', 'Messages', 'signal'],
].map(([name, about, icon, alias]) => ({name, about, icon, alias}));
const $ = id => document.getElementById(id);
const input = $('q'), list = $('results'), label = $('label'), toast = $('toast');
let shown = [], at = 0, typing = 0;

const fold = s => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();
const range = (a, n) => Array.from({length: n}, (_, i) => a + i);

function oneEdit(a, b) {
  if (a === b || Math.abs(a.length - b.length) > 1) return a === b;
  let i = 0;
  while (a[i] === b[i]) i++;
  const x = a.slice(i), y = b.slice(i);
  return x.slice(1) === y.slice(1) || x.slice(1) === y || x === y.slice(1) ||
    (x[0] === y[1] && x[1] === y[0] && x.slice(2) === y.slice(2));
}
function term(app, q) {
  const name = fold(app.name), words = [...name.matchAll(/\S+/g)];
  const hit = name.indexOf(q);
  if (hit === 0) return {score: 0, marks: range(0, q.length)};
  if (hit > 0) return {score: name[hit - 1] === ' ' ? 1 : 3, marks: range(hit, q.length)};
  if (q.length > 1 && words.map(w => w[0][0]).join('').startsWith(q)) return {score: 2, marks: words.slice(0, q.length).map(w => w.index)};
  const marks = [];
  if (q.length > 1 && name[0] === q[0]) {
    let from = 0;
    for (const c of q) { const i = name.indexOf(c, from); if (i < 0) break; marks.push(i); from = i + 1; }
    if (marks.length === q.length) return {score: 4, marks};
  }
  if (q.length > 3 && /[a-z]/.test(q)) for (const w of words) if (oneEdit(q, w[0])) return {score: 5, marks: range(w.index, w[0].length)};
  if (fold(app.about).includes(q)) return {score: 6, marks: [], detail: app.about};
  return null;
}
function search(raw) {
  const q = fold(raw).trim();
  if (!q) return apps.map(app => ({app, marks: []}));
  return apps.flatMap((app, order) => {
    if (app.alias && app.alias.startsWith(q)) return [{app, order, score: -1, marks: [], detail: 'Alias: ' + app.alias}];
    const parts = q.split(/\s+/).map(t => term(app, t));
    if (parts.includes(null)) return [];
    return [{app, order, score: parts.reduce((n, p) => n + p.score, 0), marks: parts.flatMap(p => p.marks), detail: parts.find(p => p.detail)?.detail}];
  }).sort((a, b) => a.score - b.score || a.order - b.order);
}
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text) e.textContent = text; return e; };

function draw() {
  shown = search(input.value); at = 0;
  label.textContent = input.value.trim() ? 'Results' : 'Applications';
  toast.textContent = '';
  list.replaceChildren(...shown.map(({app, marks, detail}, i) => {
    const li = el('li'); li.id = 'r' + i; li.setAttribute('role', 'option');
    let icon;
    if (app.icon) { icon = el('img'); icon.src = 'icons/' + app.icon + '.svg'; icon.alt = ''; }
    else icon = el('span', 'letter', app.name[0]);
    const name = el('span', 'name');
    [...app.name].forEach((c, j) => name.append(marks.includes(j) ? el('b', '', c) : c));
    if (detail) name.append(el('small', '', detail));
    li.append(icon, name, el('span', 'kind', 'Application'));
    li.addEventListener('click', () => { select(i); open(); });
    return li;
  }));
  if (!shown.length) list.append(el('li', 'none', 'No sample app matches. Try another name.'));
  list.scrollTop = 0; select(0);
}
function select(i) {
  at = Math.max(0, Math.min(shown.length - 1, i));
  [...list.children].forEach((li, j) => shown.length && li.setAttribute('aria-selected', j === at));
  const li = shown.length ? list.children[at] : null;
  if (!li) return input.removeAttribute('aria-activedescendant');
  input.setAttribute('aria-activedescendant', li.id);
  const bottom = li.offsetTop - list.offsetTop + 44 + 56, top = li.offsetTop - list.offsetTop;
  if (bottom > list.scrollTop + list.clientHeight) list.scrollTop = bottom - list.clientHeight;
  if (top < list.scrollTop) list.scrollTop = top;
}
function open() { if (shown.length) toast.textContent = `On your desktop, ${shown[at].app.name} opens now.`; }
const stop = () => { clearTimeout(typing); typing = 0; };

function type(text, wait = 90) {
  stop();
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) { input.value = text; return draw(); }
  let n = 0;
  input.value = ''; draw();
  const step = () => { input.value = text.slice(0, ++n); draw(); typing = n < text.length ? setTimeout(step, wait) : 0; };
  typing = setTimeout(step, 300);
}
input.addEventListener('input', () => { stop(); draw(); });
input.addEventListener('focus', stop);
input.addEventListener('keydown', e => {
  if (e.isComposing) return;
  if (e.key === 'ArrowDown') select(at + 1);
  else if (e.key === 'ArrowUp') select(at - 1);
  else if (e.key === 'Enter') open();
  else if (e.key === 'Escape') { input.value = ''; draw(); }
  else return;
  e.preventDefault();
});
$('open').addEventListener('click', open);
document.querySelectorAll('[data-q]').forEach(b => b.addEventListener('click', () => type(b.dataset.q)));
draw();

// Turn the install list into tabs. Without this script every option stays visible.
const ways = [...document.querySelectorAll('.ways article')];
const tabs = el('div', 'tabs'); tabs.setAttribute('role', 'tablist'); tabs.setAttribute('aria-label', 'Your distribution');
const pick = (i, focus) => ways.forEach((w, j) => {
  const t = tabs.children[j], on = i === j;
  w.hidden = !on; t.setAttribute('aria-selected', on); t.tabIndex = on ? 0 : -1; if (on && focus) t.focus();
});
ways.forEach((w, i) => {
  const t = el('button', '', w.dataset.tab); t.type = 'button'; t.id = 'tab-' + w.id;
  t.setAttribute('role', 'tab'); t.setAttribute('aria-controls', w.id);
  w.setAttribute('role', 'tabpanel'); w.setAttribute('aria-labelledby', t.id); w.querySelector('h3').hidden = true;
  t.addEventListener('click', () => pick(i));
  t.addEventListener('keydown', e => { const d = {ArrowRight: 1, ArrowLeft: -1}[e.key]; if (d) { e.preventDefault(); pick((i + d + ways.length) % ways.length, true); } });
  tabs.append(t);
});
document.querySelector('.ways').prepend(tabs); pick(0);

// Copy buttons only exist when they can work
if (navigator.clipboard) document.querySelectorAll('.cmd').forEach(box => {
  const b = el('button', '', 'Copy'); b.type = 'button';
  b.setAttribute('aria-label', 'Copy commands for ' + box.parentElement.querySelector('h3').textContent);
  const live = el('span', 'vh'); live.setAttribute('role', 'status');
  b.addEventListener('click', async () => {
    let ok = true;
    try { await navigator.clipboard.writeText(box.querySelector('code').textContent); } catch { ok = false; }
    b.textContent = ok ? 'Copied' : 'Failed'; live.textContent = ok ? 'Commands copied' : 'Could not copy. Select the text instead.';
    setTimeout(() => { b.textContent = 'Copy'; live.textContent = ''; }, 2000);
  });
  box.append(b, live);
});
})();
