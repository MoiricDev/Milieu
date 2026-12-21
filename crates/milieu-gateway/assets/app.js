/* Milieu Workbench client behavior (zero inline styles, CSP-clean). */
(function () {
  'use strict';

  var root = document.documentElement;
  var streamEl = document.getElementById('wb-stream');
  var diffViewEl = document.getElementById('wb-diff-view');
  var inputEl = document.getElementById('wb-input');
  var composerForm = document.getElementById('wb-composer');
  var stopBtn = document.getElementById('wb-stop-btn');
  var anchorBar = document.getElementById('wb-steer-anchor');
  var anchorTxt = document.getElementById('wb-steer-anchor-txt');
  var paletteIn = document.getElementById('wb-palette-in');
  var paletteList = document.getElementById('wb-palette-list');

  var wid = root.getAttribute('data-work-item-id') || '1';
  var cursorSeq = Number(root.getAttribute('data-cursor-seq') || '0');
  var activeLane = 'immediate';
  var observedFiles = new Set();
  var activeAnchor = '';
  var lastSessions = [];

  function saveTheme(mode) {
    root.setAttribute('data-theme', mode);
    try { localStorage.setItem('milieu-theme', mode); } catch (_) {}
    document.querySelectorAll('[data-theme-toggle]').forEach(function (b) {
      b.textContent = mode === 'dark' ? 'Obsidian' : 'Paper';
    });
  }

  (function initTheme() {
    var saved = 'dark';
    try { saved = localStorage.getItem('milieu-theme') || 'dark'; } catch (_) {}
    if (saved !== 'dark' && saved !== 'warm-light') saved = 'dark';
    saveTheme(saved);
  })();

  function submitOp(kindObj) {
    var payload = {
      work_item_id: wid,
      kind: kindObj
    };
    return fetch('/api/v1/submit', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    }).then(function (r) { return r.json().catch(function () { return {}; }); });
  }

  function renderSessions() {
    var containers = [
      document.getElementById('wb-sessions-list'),
      document.getElementById('wb-mobile-sessions'),
      document.getElementById('wb-runs-list'),
      document.getElementById('wb-mobile-runs')
    ];
    var countEl = document.getElementById('wb-sess-count');
    if (countEl && lastSessions.length) countEl.textContent = String(lastSessions.length);
    containers.forEach(function (el) {
      if (!el || !lastSessions.length) return;
      el.innerHTML = '';
      lastSessions.forEach(function (s) {
        var btn = document.createElement('button');
        btn.type = 'button';
        var isActive = String(s.work_item_id) === String(wid);
        btn.className = 'sess-row' + (isActive ? ' is-active' : '');
        var ledCls = s.turn_status === 'parked' ? 'led-warn' : (s.turn_status === 'active' ? 'led-ok' : 'led-muted');
        var info = document.createElement('span');
        info.className = 'sess-info';
        var name = document.createElement('span');
        name.className = 'sess-name';
        name.textContent = s.name || ('session-' + s.work_item_id);
        var meta = document.createElement('span');
        meta.className = 'meta mono num';
        meta.textContent = '#' + s.work_item_id + ' · ' + (s.turn_status || 'idle');
        info.appendChild(name);
        info.appendChild(meta);
        var led = document.createElement('span');
        led.className = 'led ' + ledCls;
        btn.appendChild(info);
        btn.appendChild(led);
        btn.addEventListener('click', function () {
          window.location.href = '/?work_item_id=' + encodeURIComponent(String(s.work_item_id));
        });
        el.appendChild(btn);
      });
    });
  }

  function loadSessions() {
    fetch('/api/v1/sessions')
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (data && data.result && Array.isArray(data.result.sessions)) {
          lastSessions = data.result.sessions;
          renderSessions();
        }
      })
      .catch(function () {});
  }

  function collectObservedFiles() {
    document.querySelectorAll('[data-steer-anchor]').forEach(function (el) {
      var raw = el.getAttribute('data-steer-anchor') || '';
      var clean = raw.split(':L')[0];
      if (clean.startsWith('@')) observedFiles.add(clean);
    });
  }

  function renderPalette() {
    if (!paletteList) return;
    var q = paletteIn ? paletteIn.value.trim().toLowerCase() : '';
    var items = [
      { label: '/steer', hint: 'lane', run: function () { setLane('steer'); } },
      { label: '/immediate', hint: 'lane', run: function () { setLane('immediate'); } },
      { label: '/followup', hint: 'lane', run: function () { setLane('followup'); } },
      { label: '/theme', hint: 'toggle', run: function () { saveTheme(root.getAttribute('data-theme') === 'dark' ? 'warm-light' : 'dark'); } }
    ];
    observedFiles.forEach(function (f) {
      items.push({ label: f, hint: 'file', run: function () {
        if (inputEl) { inputEl.value = (inputEl.value ? inputEl.value + ' ' : '') + f + ' '; inputEl.focus(); }
      } });
    });
    paletteList.innerHTML = '';
    items.filter(function (it) { return !q || it.label.toLowerCase().includes(q); }).forEach(function (it) {
      var b = document.createElement('button');
      b.type = 'button';
      b.className = 'palette-item';
      var l = document.createElement('span');
      l.className = 'mono';
      l.textContent = it.label;
      var h = document.createElement('span');
      h.className = 'meta mono';
      h.textContent = it.hint;
      b.appendChild(l);
      b.appendChild(h);
      b.addEventListener('click', function () {
        var dlg = document.getElementById('dlg-palette');
        if (dlg && dlg.close) dlg.close();
        it.run();
      });
      paletteList.appendChild(b);
    });
  }

  function setLane(lane) {
    activeLane = lane;
    document.querySelectorAll('[data-lane]').forEach(function (b) {
      b.classList.toggle('is-active', b.getAttribute('data-lane') === lane);
    });
  }

  function syncMobileTrace() {
    var src = document.querySelector('[data-ipanel="trace"]');
    var dst = document.getElementById('wb-mobile-trace');
    if (src && dst) dst.innerHTML = src.innerHTML;
  }

  document.addEventListener('click', function (e) {
    var t = e.target.closest('button, [data-steer-anchor]');
    if (!t) return;
    if (t.hasAttribute('data-theme-toggle')) {
      saveTheme(root.getAttribute('data-theme') === 'dark' ? 'warm-light' : 'dark');
    } else if (t.hasAttribute('data-lane')) {
      setLane(t.getAttribute('data-lane'));
    } else if (t.hasAttribute('data-itab')) {
      var tab = t.getAttribute('data-itab');
      document.querySelectorAll('[data-itab]').forEach(function (b) {
        var on = b.getAttribute('data-itab') === tab;
        b.classList.toggle('is-active', on);
        b.setAttribute('aria-selected', on ? 'true' : 'false');
      });
      document.querySelectorAll('[data-ipanel]').forEach(function (p) {
        p.hidden = p.getAttribute('data-ipanel') !== tab;
      });
    } else if (t.hasAttribute('data-mtab')) {
      var mode = t.getAttribute('data-mtab');
      document.querySelectorAll('[data-mtab]').forEach(function (b) {
        b.classList.toggle('is-active', b.getAttribute('data-mtab') === mode);
      });
      if (streamEl && diffViewEl) {
        var showDiff = mode === 'diff';
        streamEl.hidden = showDiff;
        diffViewEl.hidden = !showDiff;
        if (showDiff) {
          var card = streamEl.querySelector('.warrant-card');
          diffViewEl.innerHTML = card ? card.outerHTML : '<div class="wb-empty"><p class="meta">No parked warrant awaiting diff review.</p></div>';
        }
      }
    } else if (t.hasAttribute('data-open-dialog')) {
      var id = t.getAttribute('data-open-dialog');
      var dlg = document.getElementById(id);
      if (id === 'dlg-palette') { collectObservedFiles(); renderPalette(); }
      if (id === 'dlg-inspector') syncMobileTrace();
      if (id === 'dlg-sessions' || id === 'dlg-runs') loadSessions();
      if (dlg && dlg.showModal) dlg.showModal();
    } else if (t.hasAttribute('data-close-dialog')) {
      var cdlg = document.getElementById(t.getAttribute('data-close-dialog'));
      if (cdlg && cdlg.close) cdlg.close();
    } else if (t.hasAttribute('data-clear-anchor')) {
      activeAnchor = '';
      if (anchorBar) anchorBar.hidden = true;
    } else if (t.hasAttribute('data-steer-anchor')) {
      activeAnchor = t.getAttribute('data-steer-anchor') || '';
      if (anchorTxt && anchorBar) { anchorTxt.textContent = activeAnchor; anchorBar.hidden = false; }
      setLane('steer');
      if (inputEl) inputEl.focus();
    } else if (t.hasAttribute('data-approve')) {
      submitOp({
        type: 'resolve_park',
        turn_id: Number(t.getAttribute('data-approve')),
        expected_seq: Number(t.getAttribute('data-seq')),
        approved: true,
        approved_digest: t.getAttribute('data-digest') || '',
        scope: 'once'
      }).then(function () { window.location.reload(); });
    } else if (t.hasAttribute('data-approve-session')) {
      var scope = t.getAttribute('data-scope');
      if (!scope) return;
      submitOp({
        type: 'resolve_park',
        turn_id: Number(t.getAttribute('data-approve-session')),
        expected_seq: Number(t.getAttribute('data-seq')),
        approved: true,
        approved_digest: t.getAttribute('data-digest') || '',
        scope: scope
      }).then(function () { window.location.reload(); });
    } else if (t.hasAttribute('data-reject')) {
      submitOp({
        type: 'resolve_park',
        turn_id: Number(t.getAttribute('data-reject')),
        expected_seq: Number(t.getAttribute('data-seq')),
        approved: false
      }).then(function () { window.location.reload(); });
    } else if (t.hasAttribute('data-hunk-prev') || t.hasAttribute('data-hunk-next')) {
      var deck = t.closest('[data-hunk-deck]');
      if (!deck) return;
      var count = Number(deck.getAttribute('data-hunk-count') || '1');
      var idx = Number(deck.getAttribute('data-hunk-idx') || '0');
      var next = t.hasAttribute('data-hunk-next') ? (idx + 1) % count : (idx - 1 + count) % count;
      deck.setAttribute('data-hunk-idx', String(next));
      deck.querySelectorAll('[data-hunk-slide]').forEach(function (s) {
        s.hidden = Number(s.getAttribute('data-hunk-slide')) !== next;
      });
      var ctr = deck.querySelector('[data-hunk-counter]');
      if (ctr) ctr.textContent = (next + 1) + ' / ' + count;
    }
  });

  if (paletteIn) paletteIn.addEventListener('input', renderPalette);
  if (stopBtn) stopBtn.addEventListener('click', function () {
    submitOp({ type: 'abort_turn', turn_id: 0 });
  });
  if (composerForm && inputEl) {
    composerForm.addEventListener('submit', function (e) {
      e.preventDefault();
      var txt = inputEl.value.trim();
      if (!txt) return;
      if (activeAnchor) txt = activeAnchor + ' ' + txt;
      inputEl.value = '';
      activeAnchor = '';
      if (anchorBar) anchorBar.hidden = true;
      var kind = activeLane === 'steer'
        ? { type: 'steer', text: txt }
        : activeLane === 'followup'
          ? { type: 'followup', text: txt }
          : { type: 'new_turn', text: txt };
      submitOp(kind).then(function () { loadSessions(); });
    });
  }

  window.addEventListener('keydown', function (e) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      var dlg = document.getElementById('dlg-palette');
      if (dlg) {
        if (dlg.open) dlg.close();
        else { collectObservedFiles(); renderPalette(); dlg.showModal(); if (paletteIn) paletteIn.focus(); }
      }
    }
  });

  if (!('closedBy' in HTMLDialogElement.prototype)) {
    document.querySelectorAll('dialog[closedby="any"]').forEach(function (dialog) {
      dialog.addEventListener('click', function (ev) {
        if (ev.target !== dialog) return;
        var r = dialog.getBoundingClientRect();
        if (ev.clientY < r.top || ev.clientY > r.bottom || ev.clientX < r.left || ev.clientX > r.right) {
          dialog.close();
        }
      });
    });
  }

  // Live SSE telemetry & event cursor updates.
  try {
    var es = new EventSource('/api/v1/events?work_item_id=' + encodeURIComponent(wid) + '&since_seq=' + cursorSeq);
    es.addEventListener('surface', function (ev) {
      try {
        var msg = JSON.parse(ev.data);
        if (msg.seq) {
          cursorSeq = msg.seq;
          var seqEl = document.getElementById('wb-seq');
          if (seqEl) seqEl.textContent = String(cursorSeq);
        }
        var p = msg.payload || {};
        if (p.type === 'runtime_telemetry') {
          var tEl = document.getElementById('wb-tokens');
          var kEl = document.getElementById('wb-kv');
          var topEl = document.getElementById('wb-top-telemetry');
          if (tEl) tEl.textContent = String(p.total_tokens || 0);
          if (kEl) kEl.textContent = String(p.kv_total_pct || 0) + '%';
          if (topEl) topEl.textContent = (p.total_tokens || 0) + ' tok · KV ' + (p.kv_total_pct || 0) + '%';
        } else if (p.type === 'turn_done' || p.type === 'turn_stopped') {
          loadSessions();
        }
      } catch (_) {}
    });
    es.addEventListener('wakeup', function () {
      var dot = document.getElementById('wb-diff-dot');
      if (dot) dot.hidden = false;
      window.location.reload();
    });
    es.addEventListener('resync', function () { window.location.reload(); });
  } catch (_) {}

  loadSessions();
  collectObservedFiles();
})();
