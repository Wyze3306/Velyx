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

  var INSTANCES = [
    { av: 'M', fr: 'Principal', en: 'Main',    account: 'MainAccount',  ver: '1.26.44', on: true },
    { av: 'S', fr: 'Second',    en: 'Second',  account: 'AltAccount',   ver: '1.26.44', on: true },
    { av: 'B', fr: 'Build',     en: 'Build',   account: 'BuildAccount', ver: '1.26.44', on: false },
    { av: 'T', fr: 'Tests',     en: 'Testing', account: null,           ver: '1.25.60', on: false }
  ];

  var META = {
    fr: {
      title: 'Velyx — client utilitaire pour Minecraft Bedrock',
      all: 'Tous',
      search: 'Rechercher un module',
      none: 'Aucun module ne correspond.',
      on1: 'module actif', onN: 'modules actifs',
      swOn: 'Désactiver', swOff: 'Activer',
      noAcc: 'aucun compte', live: 'En cours', start: 'Lancer',
      inst1: 'instance lancée', instN: 'instances lancées',
      acc1: 'compte associé', accN: 'comptes associés',
      stopA: 'Arrêter', startA: 'Lancer'
    },
    en: {
      title: 'Velyx — utility client for Minecraft Bedrock',
      all: 'All',
      search: 'Search for a module',
      none: 'No module matches that.',
      on1: 'module on', onN: 'modules on',
      swOn: 'Turn off', swOff: 'Turn on',
      noAcc: 'no account', live: 'Running', start: 'Launch',
      inst1: 'instance running', instN: 'instances running',
      acc1: 'linked account', accN: 'linked accounts',
      stopA: 'Stop', startA: 'Launch'
    }
  };

  var lang = 'fr';

  function applyLang(next) {
    if (next !== 'en' && next !== 'fr') next = 'fr';
    lang = next;
    document.documentElement.lang = next;
    document.title = META[next].title;

    var nodes = document.querySelectorAll('[data-en]');
    for (var i = 0; i < nodes.length; i++) {
      var el = nodes[i];
      if (el.dataset.fr === undefined) el.dataset.fr = el.innerHTML;
      el.innerHTML = next === 'en' ? el.dataset.en : el.dataset.fr;
    }

    var holders = document.querySelectorAll('[data-en-placeholder]');
    for (var j = 0; j < holders.length; j++) {
      var h = holders[j];
      if (h.dataset.frPlaceholder === undefined) h.dataset.frPlaceholder = h.placeholder;
      h.placeholder = next === 'en' ? h.dataset.enPlaceholder : h.dataset.frPlaceholder;
      h.setAttribute('aria-label', h.placeholder);
    }

    var segs = document.querySelectorAll('.seg-btn');
    for (var k = 0; k < segs.length; k++) {
      var on = segs[k].dataset.lang === next;
      segs[k].classList.toggle('is-on', on);
      segs[k].setAttribute('aria-pressed', on ? 'true' : 'false');
    }

    try { localStorage.setItem('velyx-lang', next); } catch (e) {}

    drawLauncher();
    drawHudChips();
    drawChips();
    drawGrid();
    drawInventory();
    paintRelease();
  }

  /* ── the menu in the hero ────────────────────────────────────── */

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
  }

  function drawGrid() {
    if (!grid) return;
    var q = fold(find && find.value ? find.value : '');
    var list = menuList();
    var html = '';
    var shown = 0;

    for (var i = 0; i < list.length; i++) {
      var it = list[i];
      if (pick !== 'all' && it.cat !== pick) continue;
      if (q && fold(label(it) + ' ' + desc(it)).indexOf(q) === -1) continue;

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
      if (!card) return;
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
      drawChips();
      drawGrid();
    });
  }

  if (find) {
    find.addEventListener('input', drawGrid);
  }

  /* ── the launcher, running in the hero ────────────────────────────────── */

  var lcRows = document.getElementById('lc-rows');

  function drawLauncher() {
    if (!lcRows) return;
    var html = '';
    for (var i = 0; i < INSTANCES.length; i++) {
      var it = INSTANCES[i];
      var name = lang === 'en' ? it.en : it.fr;
      var acc = it.account || META[lang].noAcc;
      html += '<li>' +
                '<i class="av av-' + (i + 1) + '">' + it.av + '</i>' +
                '<span class="lc-name"><b>' + name + '</b><em>' + acc + '</em></span>' +
                '<span class="mono lc-ver">' + it.ver + '</span>' +
                '<button type="button" class="lc-go' + (it.on ? ' is-live' : '') + '" data-i="' + i +
                '" aria-label="' + (it.on ? META[lang].stopA : META[lang].startA) + ' — ' + name + '">' +
                  (it.on ? META[lang].live : META[lang].start) +
                '</button>' +
              '</li>';
    }
    lcRows.innerHTML = html;
    drawLauncherCount();
  }

  function drawLauncherCount() {
    var running = 0, accounts = 0;
    for (var i = 0; i < INSTANCES.length; i++) {
      if (!INSTANCES[i].on) continue;
      running++;
      if (INSTANCES[i].account) accounts++;
    }
    var c = document.getElementById('lc-count');
    var a = document.getElementById('lc-acc');
    if (c) c.textContent = running + ' ' + (running === 1 ? META[lang].inst1 : META[lang].instN);
    if (a) a.textContent = accounts + ' ' + (accounts === 1 ? META[lang].acc1 : META[lang].accN);
  }

  if (lcRows) {
    lcRows.addEventListener('click', function (e) {
      var b = e.target.closest ? e.target.closest('.lc-go') : null;
      if (!b) return;
      var it = INSTANCES[+b.dataset.i];
      it.on = !it.on;
      drawLauncher();
    });
  }

  /* ── the HUD elements ──────────────────────────────── */

  function drawHudChips() {
    var host = document.getElementById('hud-chips');
    if (!host) return;
    var html = '';
    for (var i = 0; i < MODULES.length; i++) {
      if (MODULES[i].cat !== 'hud') continue;
      html += '<li>' + label(MODULES[i]) + '</li>';
    }
    host.innerHTML = html;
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

  /* ── the download button, once there is something to download ── */

  var release = null;

  function paintRelease() {
    var meta = document.getElementById('dl-meta');
    if (!release || !meta || !release.tag) return;
    var size = release.exeSize ? ' · ' + Math.round(release.exeSize / 1048576) + ' ' + (lang === 'en' ? 'MB' : 'Mo') : '';
    var base = lang === 'en'
      ? ' · Windows 10 and 11 · 64-bit · free and open source'
      : ' · Windows 10 et 11 · 64 bits · gratuit et open source';
    meta.removeAttribute('data-en');
    meta.textContent = release.tag + size + base;
  }

  /* Every download link says which file it wants; until a release exists they
     all lead to the releases page, which is the honest answer. */
  function pointDownloads(exe, dll) {
    var links = document.querySelectorAll('[data-dl]');
    for (var i = 0; i < links.length; i++) {
      var want = links[i].dataset.dl === 'dll' ? dll : exe;
      if (want) links[i].href = want.browser_download_url;
    }
  }

  function askRelease() {
    if (!window.fetch) return;
    fetch(API, { headers: { 'Accept': 'application/vnd.github+json' } })
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (rel) {
        if (!rel || !rel.assets) return;
        var exe = null, dll = null;
        for (var i = 0; i < rel.assets.length; i++) {
          var name = rel.assets[i].name;
          if (!exe && /\.exe$/i.test(name)) exe = rel.assets[i];
          if (!dll && /\.dll$/i.test(name)) dll = rel.assets[i];
        }
        release = { tag: rel.tag_name, exeSize: exe ? exe.size : 0 };
        pointDownloads(exe, dll);
        paintRelease();
      })
      .catch(function () {});
  }

  /* ── go ──────────────────────────────────────────────────────── */

  var saved = null;
  try { saved = localStorage.getItem('velyx-lang'); } catch (e) {}
  var start = saved || ((navigator.language || 'fr').toLowerCase().indexOf('fr') === 0 ? 'fr' : 'en');

  document.addEventListener('click', function (e) {
    var b = e.target.closest ? e.target.closest('.seg-btn') : null;
    if (!b) return;
    applyLang(b.dataset.lang);
  });

  applyLang(start);
  askRelease();
})();
