// Hugo generates a shared search index. The browser never sends queries to a server.
const index = {
  {{ range .RegularPages }}
    {{ .File.BaseFileName | jsonify }}: {{ (print .Params.topic " " .Params.series " " .Plain) | lower | jsonify }},
  {{ end }}
};
const $ = (selector, root = document) => root.querySelector(selector);
const all = (selector, root = document) => Array.from(root.querySelectorAll(selector));
const html = document.documentElement;
const theme = $('#theme');
const dark = matchMedia('(prefers-color-scheme: dark)');
function updateTheme() {
  const active = html.dataset.theme || (dark.matches ? 'dark' : 'light');
  html.classList.toggle("system-dark", !html.dataset.theme && dark.matches);
  theme.setAttribute('aria-pressed', active === 'dark');
}
updateTheme();
dark.addEventListener('change', updateTheme);
theme.onclick = () => {
  html.dataset.theme = theme.getAttribute('aria-pressed') === 'true' ? 'light' : 'dark';
  try { localStorage.setItem('analyzer-theme', html.dataset.theme); } catch {}
  updateTheme();
};

const menu = $('#menu');
function expandMenu(open) {
  menu.setAttribute('aria-expanded', open);
  $('#navigation').classList.toggle('open', open);
  if (open) $('#navigation a').focus();
}
menu.onclick = () => expandMenu(menu.getAttribute('aria-expanded') !== 'true');
document.addEventListener('click', event => {
  if (!menu.contains(event.target)) expandMenu(false);
});

function initFeed() {
  const articles = all('.card');
  const buttons = all('.filters button');
  const topic = $('.topic select');
  function filter(series) {
    buttons.forEach(b => b.setAttribute('aria-pressed', b.dataset.series === series));
    let count = 0;
    for (const article of articles) {
      article.hidden = (series && series !== article.dataset.series) ||
        (topic.value && topic.value !== article.dataset.topic);
      if (!article.hidden) count++;
    }
    $('#count').textContent = count + (count === 1 ? ' article' : ' articles');
    $('#empty').hidden = count > 0;
  }
  buttons.forEach(b => b.onclick = () => filter(b.dataset.series));
  topic.onchange = () => filter($('.filters [aria-pressed="true"]').dataset.series);
  $('#empty button').onclick = () => {
    topic.value = '';
    filter('');
    buttons[0].focus();
  };
  filter('');
}
if ($('.feed')) initFeed();

const search = $('#search');
const input = $('input', search);
const hits = all('.hits a', search);
function findPosts() {
  const words = input.value.toLowerCase().trim().split(/\s+/);
  let count = 0;
  for (const link of hits) {
    const title = link.textContent.toLowerCase();
    const text = title + ' ' + index[link.dataset.key];
    link.hidden = !words.every(w => text.includes(w));
    link.dataset.score = words.every(w => title.includes(w)) ? 0 : 1;
    if (!link.hidden) count++;
  }
  const result = $('[role=status]', search);
  result.textContent = count ? count + (count === 1 ? ' result' : ' results') : 'No matches. Try a menu label or a shorter phrase.';
  // Keep the keyboard focus order identical to the visual order.
  const list = $('.hits', search);
  list.replaceChildren(...hits.slice().sort((a,b) => a.dataset.score - b.dataset.score));
  list.scrollTop = 0;
}
function openSearch() {
  expandMenu(false);
  search.showModal();
  input.select();
  findPosts();
}
$('#open-search').onclick = openSearch;
input.oninput = findPosts;
// A native search field consumes Escape to clear its text before the dialog can close.
input.onkeydown = event => {
  if (event.key === 'Escape' && !event.isComposing) {
    event.preventDefault();
    search.close();
  }
};
$('form', search).onsubmit = event => {
  event.preventDefault();
  $('.hits a:not([hidden])', search)?.click();
};
document.addEventListener('keydown', event => {
  if (event.altKey || event.ctrlKey || event.metaKey || $('dialog[open]')) return;
  if (event.key === '/' && !event.target.matches('input, textarea, select, [contenteditable]')) {
    event.preventDefault();
    openSearch();
  }
  if (event.key === 'Escape' && menu.getAttribute('aria-expanded') === 'true') {
    expandMenu(false);
    menu.focus();
  }
});

for (const dialog of all('dialog')) {
  $('[data-close]', dialog).onclick = () => dialog.close();
  dialog.addEventListener('click', event => {
    if (event.target !== dialog) return;
    const rect = dialog.getBoundingClientRect();
    if (event.clientX < rect.left || event.clientX > rect.right ||
        event.clientY < rect.top || event.clientY > rect.bottom) dialog.close();
  });
}

function initGallery(gallery) {
  const photos = all('.shot');
  const view = $('.view', gallery);
  const image = new Image();
  view.append(image);
  const actual = $('#actual');
  let current = 0;
  function zoom(on) {
    actual.setAttribute('aria-pressed', on);
    actual.textContent = on ? 'Fit image' : 'Actual size';
    view.classList.toggle('actual', on);
    view.scrollTo(0, 0);
  }
  function show(n) {
    current = (n + photos.length) % photos.length;
    const selected = photos[current];
    image.alt = $('img', selected).alt;
    image.src = selected.href;
    $('#position').textContent = (current + 1) + ' / ' + photos.length;
    $('p', gallery).textContent = $('figcaption', selected.parentElement).textContent;
    zoom(false);
  }
  photos.forEach((photo, i) => photo.onclick = event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    show(i);
    gallery.showModal();
    $('[data-close]', gallery).focus();
  });
  actual.onclick = image.onclick = () => zoom(!view.classList.contains('actual'));
  $('#previous').hidden = $('#next').hidden = photos.length < 2;
  $('#previous').onclick = () => show(current - 1);
  $('#next').onclick = () => show(current + 1);
  gallery.onkeydown = event => {
    if (view.classList.contains('actual') || photos.length < 2) return;
    if (event.key === 'ArrowLeft') show(current - 1);
    if (event.key === 'ArrowRight') show(current + 1);
  };
}
if ($('#gallery')) initGallery($('#gallery'));

for (const calculator of all('.calculator')) {
  const counters = all('input', calculator);
  function rate() {
    const values = counters.map(field => field.valueAsNumber);
    if (values.some(n => n < 0 || !Number.isSafeInteger(n))) return 'Enter four nonnegative whole counts.';
    const [startHits, startMisses, endHits, endMisses] = values;
    const hits = endHits - startHits, misses = endMisses - startMisses;
    if (hits < 0 || misses < 0) return 'A counter fell. Check the order and choose readings on the same side of a reset.';
    const total = hits + misses;
    if (!total) return 'No new lookups. The hit rate is undefined.';
    if (!Number.isSafeInteger(total)) return 'These counts are too large. Choose a shorter interval.';
    return (100 * hits / total).toFixed(1) + '% hit rate · ' + hits.toLocaleString('en-US') + ' hits in ' + total.toLocaleString('en-US') + ' lookups';
  }
  const display = () => { $('output', calculator).value = rate(); };
  calculator.oninput = display;
  $('button', calculator).onclick = () => {
    for (const field of counters) field.value = field.defaultValue;
    display();
  };
  display();
}
