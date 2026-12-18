/* Velyx launcher and module demos. No game or account access. */

(function () {
  'use strict';

  var API  = 'https://api.github.com/repos/Wyze3306/Velyx/releases/latest';

  /* ── the inventory ───────────────────────────────────────────── */

  var CATS = [
    { id: 'client',   fr: 'Client',      en: 'Client' },
    { id: 'movement', fr: 'Déplacement', en: 'Movement' },
    { id: 'combat',   fr: 'Combat',      en: 'Combat' },
    { id: 'hud',      fr: 'HUD',         en: 'HUD' },
    { id: 'render',   fr: 'Rendu',       en: 'Render' },
    { id: 'utility',  fr: 'Utilitaires', en: 'Utilities' }
  ];

  var MODULES = window.VELYX_MODULES;
  var SIMPLE = ['fps', 'crosshair', 'keystrokes', 'fullbright', 'frame_limiter',
                'performance_mode', 'streamer_mode', 'accessibility'];
  var ON = { fps: 1, crosshair: 1, keystrokes: 1 };
  var advanced = false;

  function escapeText(text) {
    return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  }

  var META = {
    fr: {
      title: 'Velyx — Lanceur Minecraft Bedrock pour Windows',
      all: 'Tous',
      search: 'Rechercher un module',
      none: 'Aucun module ne correspond.',
      on1: 'module actif', onN: 'modules actifs',
      swOn: 'Désactiver', swOff: 'Activer',
      live: 'Arrêter', start: 'Jouer',
      inst1: 'instance lancée', instN: 'instances lancées',
      stopA: 'Arrêter', startA: 'Lancer'
    },
    en: {
      title: 'Velyx — Minecraft Bedrock launcher for Windows',
      all: 'All',
      search: 'Search for a module',
      none: 'No module matches that.',
      on1: 'module on', onN: 'modules on',
      swOn: 'Turn off', swOff: 'Turn on',
      live: 'Stop', start: 'Play',
      inst1: 'instance running', instN: 'instances running',
      stopA: 'Stop', startA: 'Launch'
    }
  };

  var lang = 'en';

  /* Module explorer */

  var grid  = document.getElementById('grid');
  var chips = document.getElementById('chips');
  var find  = document.getElementById('find');
  var count = document.getElementById('count');
  var pick  = 'all';

  function menuList() {
    return advanced ? MODULES : MODULES.filter(function (m) { return SIMPLE.indexOf(m.id) !== -1; });
  }

  function label(item) { return escapeText(lang === 'en' ? item.en : item.fr); }
  function desc(item)  { return escapeText(lang === 'en' ? item.den : item.dfr); }

  function fold(s) {
    return s.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');
  }

  function drawChips() {
    if (!chips) return;
    if (!advanced) { chips.innerHTML = ''; return; }
    var used = {};
    var list = menuList();
    for (var i = 0; i < list.length; i++) used[list[i].cat] = 1;

    var html = '<button type="button" class="chip' + (pick === 'all' ? ' is-on' : '') +
               '" data-cat="all">' + META[lang].all + '</button>';
    for (var c = 0; c < CATS.length; c++) {
      if (!used[CATS[c].id]) continue;
      html += '<button type="button" class="chip' + (pick === CATS[c].id ? ' is-on' : '') +
              '" data-cat="' + CATS[c].id + '">' + CATS[c][lang] + '</button>';
    }
    chips.innerHTML = html;
    syncChips();
  }

  function syncChips() {
    for (const button of chips.children) {
      const active = button.dataset.cat === pick;
      button.setAttribute('aria-pressed', String(active));
      button.classList.toggle('is-on', active);
    }
  }

  function drawGrid() {
    if (!grid) return;
    var q = fold(find.value.trim());
    var list = menuList();
    var html = '';
    var shown = 0;

    for (var i = 0; i < list.length; i++) {
      var it = list[i];
      if (pick !== 'all' && it.cat !== pick) continue;
      if (q && fold(it.en + ' ' + it.fr + ' ' + it.den + ' ' + it.dfr + ' ' + it.id).indexOf(q) === -1) continue;

      var on = !!ON[it.id];
      html += '<button type="button" role="switch" aria-checked="' + (on ? 'true' : 'false') +
              '" class="mcard' + (on ? ' is-on' : '') + '"' +
              (it.unavailable ? ' disabled' : '') + ' data-id="' + escapeText(it.id) + '"' +
              ' aria-label="' + (on ? META[lang].swOn : META[lang].swOff) + ' — ' + label(it) + '">' +
                '<span class="bar"></span>' +
                '<span class="txt">' +
                  '<span class="nm">' + label(it) + '</span>' +
                  '<span class="ds">' + (it.unavailable ? (lang === 'fr' ? 'Indisponible' : 'Unavailable') : desc(it)) + '</span>' +
                '</span>' +
                '<span class="sw"></span>' +
              '</button>';
      shown++;
    }

    grid.innerHTML = shown ? html : '<p class="menu-empty">' + META[lang].none + '</p>';
    drawCount();
  }

  function drawCount() {
    if (!count) return;
    var n = 0, list = menuList();
    for (var i = 0; i < list.length; i++) if (ON[list[i].id]) n++;
    count.textContent = n + ' ' + (n === 1 ? META[lang].on1 : META[lang].onN);
  }

  if (grid) {
    grid.addEventListener('click', function (e) {
      var card = e.target.closest ? e.target.closest('.mcard') : null;
      if (!card || card.disabled) return;
      var id = card.dataset.id;
      if (ON[id]) delete ON[id]; else ON[id] = 1;
      var on = !!ON[id];
      card.classList.toggle('is-on', on);
      card.setAttribute('aria-checked', on ? 'true' : 'false');
      var name = card.querySelector('.nm').textContent;
      card.setAttribute('aria-label', (on ? META[lang].swOn : META[lang].swOff) + ' — ' + name);
      drawCount();
    });
  }

  document.querySelectorAll('[data-mode]').forEach(function (button) {
    button.addEventListener('click', function () {
      advanced = button.dataset.mode === 'advanced';
      document.querySelectorAll('[data-mode]').forEach(function (item) {
        item.setAttribute('aria-pressed', item === button ? 'true' : 'false');
      });
      pick = 'all';
      find.value = '';
      drawChips();
      drawGrid();
      grid.scrollTop = 0;
    });
  });

  if (chips) {
    chips.addEventListener('click', function (e) {
      var b = e.target.closest ? e.target.closest('.chip') : null;
      if (!b) return;
      pick = b.dataset.cat;
      syncChips();
      grid.scrollTop = 0;
      drawGrid();
    });
  }

  if (find) {
    find.addEventListener('input', function () { drawGrid(); grid.scrollTop = 0; });
  }

  /* ── the full list ───────────────────────────────────────────── */

  function drawInventory() {
    var host = document.getElementById('mod-cols');
    if (!host) return;
    var html = '';
    for (var c = 0; c < CATS.length; c++) {
      var cat = CATS[c], items = '', n = 0;
      for (var i = 0; i < MODULES.length; i++) {
        if (MODULES[i].cat !== cat.id) continue;
        items += '<li>' + label(MODULES[i]) + '</li>';
        n++;
      }
      html += '<div class="mod-group">' +
                '<div class="mod-head">' +
                  '<span class="mod-cat">' + cat[lang] + '</span>' +
                  '<span class="mod-n">' + n + '</span>' +
                '</div>' +
                '<ul class="mod-list">' + items + '</ul>' +
              '</div>';
    }
    host.innerHTML = html;
  }

  const $ = id => document.getElementById(id);
  const all = selector => [...document.querySelectorAll(selector)];
  const text = (en, fr) => lang === 'en' ? en : fr;
  const icon = id => `<svg aria-hidden="true"><use href="#${id}"/></svg>`;
  const select = (buttons, active) => {
    for (const b of buttons) b.setAttribute('aria-pressed', String(b === active));
  };

  // Each demo session lives only in this tab. The only persisted choice is the locale.
  const defaults = () => [
    {en: 'Survival', fr: 'Survie', profile: 0, on: false},
    {en: 'PvP Arena', fr: 'Arène PvP', profile: 1, on: true},
    {en: 'Creative', fr: 'Créatif', profile: 2, on: true},
    {en: 'Sky Islands', fr: 'Îles célestes', profile: 0, on: false}
  ];
  let instances = defaults();
  const rows = $('lc-rows');

  // Isometric blocks echo the instance picker in the desktop app.
  function cube(index) {
    const palettes = [
      ['#b2d878','#79ae50','#508840','#a77552','#835439'],
      ['#cbadff','#a37cea','#8154bd','#7750b0','#58398b'],
      ['#ffccdc','#ef96bb','#ca78aa','#be6292','#924675'],
      ['#b3ecff','#77c7eb','#529fd0','#7696c0','#52649b']
    ];
    const [top,left,right,soil,shadow] = palettes[index % palettes.length];
    const faces = [
      ['matrix(1 .5 0 1 1 13)',soil,left],
      ['matrix(1 -.5 0 1 24 24.5)',shadow,right]
    ].map(([transform,base,grass]) => `<g transform="${transform}">
      <path fill="${base}" d="M0 0h23v23H0z"/>
      <path fill="${grass}" d="M0 0h23v7h-5V5h-4v4H9V7H5v4H0Z"/>
      <path fill="#fff" opacity=".21" d="M0 2h5v3H0zM9 10h5v4H9zM18 16h5v3h-5zM4 19h4v4H4z"/>
      <path fill="#261443" opacity=".17" d="M5 5h4v3H5zM14 17h4v4h-4zM1 12h5v4H1zM18 8h5v4h-5z"/>
    </g>`).join('');
    return `<svg class="cube" aria-hidden="true" viewBox="0 0 48 50">
      <path fill="${top}" d="m1 13 23-11.5L47 13v1L24 25 1 14Z"/>
      <path fill="${left}" opacity=".57" d="m11 10 5-2.5 5 2.5-5 2.5zM23 18l5-2.5 5 2.5-5 2.5zM29 9l4-2 4 2-4 2Z"/>
      <path fill="white" opacity=".4" d="m20 11 5-2.5 5 2.5-5 2.5zM11 15l4-2 4 2-4 2Z"/>${faces}</svg>`;
  }

  function drawLauncher() {
    const labels = all('#profile option').map(el => el.textContent);
    rows.innerHTML = instances.map((it, i) => {
      const name = escapeText(it[lang]);
      const action = it.on ? META[lang].stopA : META[lang].startA;
      return `<li>${cube(i)}<span class="lc-name"><b>${name}</b>
        <span>${labels[it.profile]} · ${[text('Smooth','Fluidité'),text('Multi-window','Multi'),text('Battery saver','Éco')][it.profile]}</span></span>
        <span class="lc-ver">1.26.51.1</span>
        <button class="lc-go${it.on ? ' is-live' : ''}" data-i="${i}" aria-label="${action} · ${name}">
          ${it.on ? '<i class="dot"></i>' : icon('play')}${it.on ? META[lang].live : META[lang].start}
        </button></li>`;
    }).join('');
    const n = instances.filter(it => it.on).length;
    $('lc-count').textContent = n + ' ' + (n === 1 ? META[lang].inst1 : META[lang].instN);
  }

  rows.addEventListener('click', event => {
    const button = event.target.closest('button');
    if (!button) return;
    const i = Number(button.dataset.i);
    instances[i].on = !instances[i].on;
    drawLauncher();
    rows.querySelectorAll('button')[i].focus({preventScroll:true});
  });
  $('reset-instances').onclick = () => { instances = defaults(); drawLauncher(); rows.scrollTop = 0; };
  const dialog = $('create');
  const field = $('instance-name');
  $('new').onclick = () => {
    dialog.querySelector('form').reset();
    field.setCustomValidity('');
    dialog.showModal();
    field.focus();
  };
  $('cancel').onclick = () => dialog.close();
  field.oninput = () => field.setCustomValidity('');
  dialog.querySelector('form').onsubmit = event => {
    event.preventDefault();
    const name = field.value.trim();
    if (!name || instances.some(it => fold(it[lang]) === fold(name))) {
      field.setCustomValidity(text('Choose a unique name.', 'Choisis un nom unique.'));
      field.reportValidity();
      return;
    }
    instances.unshift({en:name, fr:name, profile:Number($('profile').value), on:false});
    dialog.close();
    drawLauncher();
    rows.scrollTop = 0;
    rows.querySelector('button').focus({preventScroll:true});
  };
  $('theme').onclick = () => {
    const dark = document.querySelector('.window').classList.toggle('dark');
    $('theme').setAttribute('aria-pressed', String(dark));
  };

  function showPanel(id) {
    const tabs = all('[data-panel]');
    select(tabs, tabs.find(tab => tab.dataset.panel === id));
    all('.pane').forEach(p => { p.hidden = p.id !== id; });
    if (id === 'shaders') previewShader();
    if (id === 'hud') layoutHud();
  }
  all('[data-panel]').forEach(tab => { tab.onclick = () => showPanel(tab.dataset.panel); });
  $('try').onclick = () => {
    showPanel('instances');
    document.querySelector('[data-panel]').focus({preventScroll:true});
  };

  // Store relative positions so the HUD stays within the scene on resize.
  const stage = document.querySelector('.stage');
  const widgets = all('.widget');
  const clamp = value => Math.max(0, Math.min(1, value));
  function place(el, x, y) {
    el.dataset.left = clamp(x);
    el.dataset.top = clamp(y);
    el.style.left = clamp(x) * (stage.clientWidth - el.offsetWidth) + 'px';
    el.style.top = clamp(y) * (stage.clientHeight - el.offsetHeight) + 'px';
  }
  function layoutHud(reset = false) {
    widgets.forEach(el => {
      const d = el.dataset;
      if (reset || d.left == null) place(el, d.x/100, d.y/100);
      else place(el, Number(d.left), Number(d.top));
    });
  }
  for (const el of widgets) {
    let drag;
    el.onpointerdown = event => {
      if (!event.isPrimary || event.button !== 0) return;
      el.setPointerCapture(event.pointerId);
      const rect = el.getBoundingClientRect();
      drag = [event.clientX - rect.x, event.clientY - rect.y];
    };
    el.onpointermove = event => {
      if (!drag || !el.hasPointerCapture(event.pointerId)) return;
      const r = stage.getBoundingClientRect();
      place(el,(event.clientX-r.left-drag[0])/(r.width-el.offsetWidth),
        (event.clientY-r.top-drag[1])/(r.height-el.offsetHeight));
    };
    el.onlostpointercapture = () => { drag = null; };
    el.onkeydown = event => {
      const delta = {ArrowLeft:[-1,0],ArrowRight:[1,0],ArrowUp:[0,-1],ArrowDown:[0,1]}[event.key];
      if (!delta) return;
      event.preventDefault();
      place(el,Number(el.dataset.left)+delta[0]*.025,Number(el.dataset.top)+delta[1]*.025);
    };
  }
  window.addEventListener('resize', () => { if (!$('hud').hidden) layoutHud(); });
  $('reset-hud').onclick = () => layoutHud(true);

  // Approximate the two bundled colour passes on the demo landscape.
  // Cache endpoints. Dragging only mixes the cached image with the original.
  const landscape = document.querySelector('.valley');
  const canvas = $('filtered');
  const cache = {};
  let shader = 'aurore', frame = 0;
  function tint(pixels, name) {
    function curve(c) { return .62*c + .38*c*c*(3-2*c); }
    const result = new Uint8ClampedArray(pixels);
    for (let i=0; i<pixels.length; i+=4) {
      let r=pixels[i]/255, g=pixels[i+1]/255, b=pixels[i+2]/255;
      if (name === 'aurore') { r=curve(r); g=curve(g); b=curve(b); }
      const l=.2126*r + .7152*g + .0722*b;
      if (name === 'aurore') {
        result[i]=255*(.77*r**.92 + .23*(.045+.955*l));
        result[i+1]=255*(.77*g**1.07 + .23*(.03+.79*l));
        result[i+2]=255*(.77*b**1.01 + .23*(.11+.54*l));
      } else {
        result[i]=255*((r*1.08-.08*l)*1.02+.028);
        result[i+1]=255*((g*1.08-.08*l)*.975+.016);
        result[i+2]=255*((b*1.08-.08*l)*.89+.012);
      }
    }
    return result;
  }

  function previewShader() {
    if (!landscape.naturalWidth || $('shaders').hidden) return;
    const value = Number($('intensity').value);
    $('value').textContent = value + '%';
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      const ctx = canvas.getContext('2d');
      if (!cache.source) {
        ctx.drawImage(landscape,0,0,canvas.width,canvas.height);
        cache.source=ctx.getImageData(0,0,canvas.width,canvas.height).data;
        cache.out=ctx.createImageData(canvas.width,canvas.height);
      }
      const source=cache.source;
      const target=cache[shader] ||= tint(source, shader);
      const out=cache.out.data;
      for(let i=0;i<source.length;i++) out[i]=source[i]+(target[i]-source[i])*value/100;
      ctx.putImageData(cache.out,0,0);
    });
  }
  landscape.addEventListener('load', previewShader);
  $('intensity').oninput = previewShader;
  all('[data-shader]').forEach(button => {
    button.onclick = () => {
      shader = button.dataset.shader;
      select(all('[data-shader]'), button);
      previewShader();
    };
  });

  function applyLang(next) {
    lang = next === 'fr' ? 'fr' : 'en';
    document.documentElement.lang = lang;
    document.title = META[lang].title;
    for (const el of all('[data-fr]')) {
      el.dataset.en ??= el.textContent;
      el.textContent = el.dataset[lang];
    }
    for (const el of all('[data-label]')) {
      el.dataset.originalLabel ??= el.getAttribute('aria-label');
      el.setAttribute('aria-label', text(el.dataset.originalLabel, el.dataset.label));
    }
    find.placeholder = META[lang].search;
    $('lang').querySelector('span').textContent = lang.toUpperCase();
    select(all('[data-lang]'), document.querySelector(`[data-lang="${lang}"]`));
    drawLauncher();
    drawChips();
    drawGrid();
    drawInventory();
  }
  function dropdown(show) {
    $('languages').hidden = !show;
    $('lang').setAttribute('aria-expanded', String(show));
  }
  function navigation(show) {
    $('nav').classList.toggle('open', show);
    $('hamburger').setAttribute('aria-expanded', String(show));
  }
  $('lang').onclick = () => dropdown($('languages').hidden);
  $('hamburger').onclick = () => navigation(!$('nav').classList.contains('open'));
  all('[data-lang]').forEach(button => {
    button.onclick = () => {
      applyLang(button.dataset.lang);
      try { localStorage.setItem('velyx-lang', lang); } catch { /* session only */ }
      dropdown(false);
      $('lang').focus();
    };
  });
  document.addEventListener('click', event => {
    if (!event.target.closest('.locale')) dropdown(false);
    if (!event.target.closest('#hamburger')) navigation(false);
  });
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape') {
      if (!$('languages').hidden) $('lang').focus();
      if ($('nav').classList.contains('open')) $('hamburger').focus();
      dropdown(false);
      navigation(false);
    }
  });
  function followHash() {
    const id = location.hash.slice(1);
    if (['instances','shaders','hud'].includes(id)) {
      showPanel(id);
      $('launcher').scrollIntoView();
    }
    const active = id === 'settings' ? 'modules' : ['hud','instances','shaders'].includes(id) ? 'launcher' : id;
    if (id==='settings') $('modules').scrollIntoView();
    all('#nav a').forEach(a => {
      if (a.hash.slice(1)===active) a.setAttribute('aria-current','location');
      else a.removeAttribute('aria-current');
    });
  }
  let saved;
  try { saved = localStorage.getItem('velyx-lang'); } catch { /* English by default */ }
  applyLang(saved);
  window.addEventListener('hashchange', followHash);
  followHash();

  // Downloads work without JavaScript or a successful GitHub API request.
  if (window.fetch) {
    fetch(API, {headers:{Accept:'application/vnd.github+json'}})
      .then(r => r.ok ? r.json() : null)
      .then(release => {
        if (release && /^v\d+\.\d+\.\d+$/.test(release.tag_name)) {
          all('[data-version]').forEach(el => { el.textContent=release.tag_name; });
        }
      }).catch(() => {});
  }
})();
