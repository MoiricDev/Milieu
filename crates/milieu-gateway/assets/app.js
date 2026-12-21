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
  var errorBar = document.getElementById('wb-error-banner');
  var errorTxt = document.getElementById('wb-error-txt');
  var paletteIn = document.getElementById('wb-palette-in');
  var paletteList = document.getElementById('wb-palette-list');
  var connLed = document.getElementById('wb-conn-led');
  var statusLabel = document.getElementById('wb-status-label');
  var turnStateEl = document.getElementById('wb-turn-state');

  var view = root.getAttribute('data-view') || 'session';
  var isHome = view === 'home';
  var wid = root.getAttribute('data-work-item-id') || '1';
  var cursorSeq = Number(root.getAttribute('data-cursor-seq') || '0');
  var activeLane = 'immediate';
  var observedFiles = new Set();
  var activeAnchor = '';
  var lastSessions = [];
  var localReqSeq = 0;

  var activeArticle = null;
  var activeTurnId = null;
  var activeRawText = '';
  var activeRawReasoning = '';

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

  function showError(msg) {
    if (errorBar && errorTxt) {
      errorTxt.textContent = String(msg || 'Request failed');
      errorBar.hidden = false;
    } else if (statusLabel) {
      statusLabel.textContent = String(msg || 'error');
    }
  }

  function clearError() {
    if (errorBar) errorBar.hidden = true;
  }

  function setStatus(txt) {
    if (statusLabel) statusLabel.textContent = txt;
    if (turnStateEl) turnStateEl.textContent = txt;
  }

  function isNearBottom() {
    if (!streamEl) return false;
    return (streamEl.scrollHeight - streamEl.scrollTop - streamEl.clientHeight) < 120;
  }

  function scrollToBottom(force) {
    if (!streamEl) return;
    if (force || isNearBottom()) streamEl.scrollTop = streamEl.scrollHeight;
  }

  function nextReqId() {
    localReqSeq = (localReqSeq + 1) % 1000;
    return String(Date.now() * 1000 + localReqSeq);
  }

  function activeSessionWid() {
    var act = lastSessions.find(function (s) { return s.active; });
    return act ? String(act.work_item_id) : wid;
  }

  function submitOpRaw(targetWid, kindObj) {
    return fetch('/api/v1/submit', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        request_id: nextReqId(),
        work_item_id: String(targetWid),
        kind: kindObj
      })
    }).then(function (r) {
      return r.json().catch(function () { return {}; }).then(function (data) {
        var ok = r.ok && data.ok !== false;
        return { ok: ok, status: r.status, data: data };
      });
    }).catch(function (err) {
      return { ok: false, status: 0, data: { error: { detail: String(err) } } };
    });
  }

  function submitOp(kindObj, targetWidOverride) {
    var target = targetWidOverride ? String(targetWidOverride) : wid;
    return submitOpRaw(target, kindObj).then(function (res) {
      if (res.ok) return res;
      var code = res.data && res.data.error ? res.data.error.code : '';
      if (code === 'inactive_work_item') {
        var sess = lastSessions.find(function (s) { return String(s.work_item_id) === String(target); });
        var curActive = (res.data.error && res.data.error.active_work_item_id) || activeSessionWid();
        if (sess && sess.name && String(curActive) !== String(target)) {
          return submitOpRaw(curActive, {
            type: 'control',
            command: { op: 'session_switch', name: sess.name }
          }).then(function (sw) {
            if (!sw.ok) return sw;
            return submitOpRaw(target, kindObj);
          });
        }
      }
      return res;
    });
  }

  function appendInlineMd(parent, text) {
    var re = /(\*\*[^*\n]+\*\*|`[^`\n]+`)/g;
    var last = 0;
    var m;
    while ((m = re.exec(text)) !== null) {
      if (m.index > last) parent.appendChild(document.createTextNode(text.slice(last, m.index)));
      var tok = m[0];
      if (tok.startsWith('**')) {
        var strong = document.createElement('strong');
        strong.textContent = tok.slice(2, -2);
        parent.appendChild(strong);
      } else {
        var code = document.createElement('code');
        code.textContent = tok.slice(1, -1);
        parent.appendChild(code);
      }
      last = re.lastIndex;
    }
    if (last < text.length) parent.appendChild(document.createTextNode(text.slice(last)));
  }

  function formatMarkdown(raw) {
    var frag = document.createDocumentFragment();
    var lines = String(raw || '').replace(/\r\n/g, '\n').split('\n');
    var i = 0;
    while (i < lines.length) {
      var line = lines[i];
      if (line.trim().startsWith('```')) {
        var codeLines = [];
        i += 1;
        while (i < lines.length && !lines[i].trim().startsWith('```')) {
          codeLines.push(lines[i]);
          i += 1;
        }
        i += 1;
        var pre = document.createElement('pre');
        var codeEl = document.createElement('code');
        codeEl.textContent = codeLines.join('\n');
        pre.appendChild(codeEl);
        frag.appendChild(pre);
      } else if (/^\s*[-*]\s+/.test(line)) {
        var ul = document.createElement('ul');
        while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
          var li = document.createElement('li');
          appendInlineMd(li, lines[i].replace(/^\s*[-*]\s+/, ''));
          ul.appendChild(li);
          i += 1;
        }
        frag.appendChild(ul);
      } else if (!line.trim()) {
        i += 1;
      } else {
        var pLines = [];
        while (i < lines.length && lines[i].trim() && !lines[i].trim().startsWith('```') && !/^\s*[-*]\s+/.test(lines[i])) {
          pLines.push(lines[i]);
          i += 1;
        }
        var p = document.createElement('p');
        pLines.forEach(function (pl, idx) {
          if (idx > 0) p.appendChild(document.createElement('br'));
          appendInlineMd(p, pl);
        });
        frag.appendChild(p);
      }
    }
    return frag;
  }

  function renderAllMarkdown() {
    document.querySelectorAll('.msg-asst .msg-body').forEach(function (el) {
      if (el.getAttribute('data-md-done') === '1') return;
      var raw = el.textContent || '';
      el.textContent = '';
      el.appendChild(formatMarkdown(raw));
      el.setAttribute('data-md-done', '1');
    });
  }

  function removeEmptyBanner() {
    if (!streamEl) return;
    var empty = streamEl.querySelector('.wb-empty');
    if (empty) empty.remove();
  }

  function appendUserMessage(text) {
    if (!streamEl) return;
    removeEmptyBanner();
    var art = document.createElement('article');
    art.className = 'msg msg-user';
    var hdr = document.createElement('div');
    hdr.className = 'meta';
    hdr.textContent = 'Prompt';
    var body = document.createElement('div');
    body.className = 'msg-body';
    body.textContent = text;
    art.appendChild(hdr);
    art.appendChild(body);
    streamEl.appendChild(art);
    scrollToBottom(true);
  }

  function ensureStreamingArticle(turnId) {
    if (!streamEl) return null;
    if (activeArticle && String(activeTurnId) === String(turnId)) return activeArticle;
    removeEmptyBanner();
    var existing = streamEl.querySelector('.msg-asst[data-streaming="true"]');
    if (existing) {
      activeArticle = existing;
      activeTurnId = turnId;
      return existing;
    }
    var art = document.createElement('article');
    art.className = 'msg msg-asst';
    art.setAttribute('data-streaming', 'true');
    if (turnId != null) art.setAttribute('data-turn-id', String(turnId));
    var hdr = document.createElement('div');
    hdr.className = 'meta';
    hdr.textContent = 'Assistant · streaming';
    var body = document.createElement('div');
    body.className = 'msg-body';
    body.setAttribute('data-role', 'body');
    art.appendChild(hdr);
    art.appendChild(body);
    streamEl.appendChild(art);
    activeArticle = art;
    activeTurnId = turnId;
    activeRawText = '';
    activeRawReasoning = '';
    scrollToBottom(true);
    return art;
  }

  function sealStreamingArticle(finalStatus) {
    if (!activeArticle) {
      var found = streamEl ? streamEl.querySelector('.msg-asst[data-streaming="true"]') : null;
      if (!found) return;
      activeArticle = found;
      var bodyExisting = found.querySelector('[data-role="body"]');
      activeRawText = bodyExisting ? (bodyExisting.textContent || '') : '';
    }
    var body = activeArticle.querySelector('[data-role="body"]');
    if (body) {
      body.textContent = '';
      body.appendChild(formatMarkdown(activeRawText));
      body.setAttribute('data-md-done', '1');
    }
    var hdr = activeArticle.querySelector('.meta');
    if (hdr) hdr.textContent = 'Assistant';
    var thSum = activeArticle.querySelector('[data-role="thinking"] summary span');
    if (thSum) thSum.textContent = 'Thought';
    activeArticle.removeAttribute('data-streaming');
    activeArticle = null;
    activeTurnId = null;
    activeRawText = '';
    activeRawReasoning = '';
    setStatus(finalStatus || 'sealed');
  }

  function upsertToolCard(p) {
    if (!streamEl) return;
    removeEmptyBanner();
    var callId = String(p.call_id || p.tool_name || 'tool');
    var card = streamEl.querySelector('[data-call-id="' + callId.replace(/"/g, '') + '"]');
    if (!card) {
      card = document.createElement('details');
      card.className = 'tool-row';
      card.setAttribute('data-call-id', callId);
      var sum = document.createElement('summary');
      sum.className = 'tool-summary';
      var glyph = document.createElement('span');
      glyph.setAttribute('data-role', 'glyph');
      var name = document.createElement('span');
      name.className = 'mono tool-name';
      name.setAttribute('data-role', 'name');
      var prev = document.createElement('span');
      prev.className = 'meta mono tool-preview';
      prev.setAttribute('data-role', 'preview');
      sum.appendChild(glyph);
      sum.appendChild(name);
      sum.appendChild(prev);
      var det = document.createElement('div');
      det.className = 'tool-detail mono meta';
      det.setAttribute('data-role', 'detail');
      card.appendChild(sum);
      card.appendChild(det);
      streamEl.appendChild(card);
    }
    var g = card.querySelector('[data-role="glyph"]');
    if (g) {
      if (p.running) { g.className = 'warn-txt'; g.textContent = '◐'; }
      else if (p.exit_code === 0 || p.exit_code == null) { g.className = 'ok-txt'; g.textContent = '✓'; }
      else { g.className = 'err-txt'; g.textContent = '✕'; }
    }
    var n = card.querySelector('[data-role="name"]');
    if (n) n.textContent = p.tool_name || 'tool';
    var pr = card.querySelector('[data-role="preview"]');
    if (pr) pr.textContent = p.args_preview || p.output_preview || '';
    var dt = card.querySelector('[data-role="detail"]');
    if (dt) dt.textContent = p.output_preview || p.args_preview || '';
    scrollToBottom(false);
  }

  function handleSurfaceEvent(msg) {
    if (!msg) return;
    if (msg.seq) {
      cursorSeq = msg.seq;
      var seqEl = document.getElementById('wb-seq');
      if (seqEl) seqEl.textContent = String(cursorSeq);
    }
    var p = (msg && msg.payload) ? msg.payload : msg;
    var kind = p.type || '';
    if (kind === 'turn_started') {
      clearError();
      setStatus('active');
      ensureStreamingArticle(p.turn_id);
    } else if (kind === 'reasoning_delta') {
      var artR = ensureStreamingArticle(p.turn_id);
      if (artR && p.delta) {
        activeRawReasoning += String(p.delta);
        var th = artR.querySelector('[data-role="thinking"]');
        if (!th) {
          th = document.createElement('details');
          th.className = 'tool-row';
          th.setAttribute('data-role', 'thinking');
          var s = document.createElement('summary');
          s.className = 'tool-summary';
          var st = document.createElement('span');
          st.className = 'meta mono';
          st.textContent = 'Thinking…';
          s.appendChild(st);
          var d = document.createElement('div');
          d.className = 'tool-detail mono meta';
          th.appendChild(s);
          th.appendChild(d);
          var bRef = artR.querySelector('[data-role="body"]');
          artR.insertBefore(th, bRef || null);
        }
        var det = th.querySelector('.tool-detail');
        if (det) det.textContent = activeRawReasoning;
        scrollToBottom(false);
      }
    } else if (kind === 'text_delta') {
      var artT = ensureStreamingArticle(p.turn_id);
      if (artT && p.delta) {
        var near = isNearBottom();
        activeRawText += String(p.delta);
        var b = artT.querySelector('[data-role="body"]');
        if (b) b.textContent = activeRawText;
        scrollToBottom(near);
      }
    } else if (kind === 'retract') {
      activeRawText = '';
      if (activeArticle) {
        var rb = activeArticle.querySelector('[data-role="body"]');
        if (rb) rb.textContent = '';
      }
    } else if (kind === 'tool_call_card') {
      upsertToolCard(p);
    } else if (kind === 'runtime_telemetry') {
      var tEl = document.getElementById('wb-tokens');
      var kEl = document.getElementById('wb-kv');
      var cEl = document.getElementById('wb-cost');
      var barEl = document.getElementById('wb-kv-bar');
      var topEl = document.getElementById('wb-top-telemetry');
      var tok = p.total_tokens || 0;
      var kv = p.kv_total_pct || 0;
      if (tEl) tEl.textContent = String(tok);
      if (kEl) kEl.textContent = String(kv) + '%';
      if (cEl && p.turn_cost_uusd != null) cEl.textContent = '$' + (p.turn_cost_uusd / 1000000).toFixed(4);
      if (topEl) topEl.textContent = tok + ' tok · KV ' + kv + '%';
      if (barEl) barEl.setAttribute('aria-valuenow', String(kv));
    } else if (kind === 'turn_done') {
      sealStreamingArticle(p.status || 'sealed');
      loadSessions();
    } else if (kind === 'turn_stopped') {
      sealStreamingArticle('stopped');
      loadSessions();
    } else if (kind === 'control_applied') {
      loadSessions();
    } else if (kind === 'turn_parked') {
      var dot = document.getElementById('wb-diff-dot');
      if (dot) dot.hidden = false;
      window.location.reload();
    }
  }

  function buildSessionLink(s, showActive) {
    var link = document.createElement('a');
    link.href = '/?work_item_id=' + encodeURIComponent(String(s.work_item_id));
    var isActive = showActive && !isHome && String(s.work_item_id) === String(wid);
    link.className = 'sess-row' + (isActive ? ' is-active' : '');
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
    link.appendChild(info);
    link.appendChild(led);
    return link;
  }

  function renderSessions() {
    var countEl = document.getElementById('wb-sess-count');
    if (countEl) countEl.textContent = String(lastSessions.length);
    var targets = [
      { id: 'wb-sessions-list', empty: 'No sessions yet.', active: true },
      { id: 'wb-mobile-sessions', empty: 'No sessions yet.', active: true },
      { id: 'wb-home-sessions', empty: 'No sessions yet.', active: false },
      { id: 'wb-runs-list', empty: 'No runs yet.', active: true },
      { id: 'wb-mobile-runs', empty: 'No runs yet.', active: true }
    ];
    targets.forEach(function (t) {
      var el = document.getElementById(t.id);
      if (!el) return;
      el.textContent = '';
      if (!lastSessions.length) {
        var note = document.createElement('span');
        note.className = 'meta wb-empty-note';
        note.textContent = t.empty;
        el.appendChild(note);
        return;
      }
      lastSessions.forEach(function (s) { el.appendChild(buildSessionLink(s, t.active)); });
    });
  }

  function extractSessions(data) {
    if (!data) return [];
    if (Array.isArray(data.sessions)) return data.sessions;
    if (data.result && Array.isArray(data.result.sessions)) return data.result.sessions;
    return [];
  }

  function loadSessions() {
    return fetch('/api/v1/sessions')
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (data) { lastSessions = extractSessions(data); renderSessions(); }
        return lastSessions;
      })
      .catch(function () { return lastSessions; });
  }

  function pollForNewSession(known, name, triesLeft) {
    return loadSessions().then(function (list) {
      var created = list.find(function (s) { return s.name === name; })
        || list.find(function (s) { return !known.has(String(s.work_item_id)); });
      if (created && created.work_item_id != null) {
        window.location.href = '/?work_item_id=' + encodeURIComponent(String(created.work_item_id));
        return;
      }
      if (triesLeft <= 1) {
        showError('Session created but did not appear in list yet. Refresh to view.');
        return;
      }
      return new Promise(function (resolve) { setTimeout(resolve, 150); })
        .then(function () { return pollForNewSession(known, name, triesLeft - 1); });
    });
  }

  function createNewSession() {
    clearError();
    loadSessions().then(function (curList) {
      var known = new Set(curList.map(function (s) { return String(s.work_item_id); }));
      var stamp = new Date().toISOString().slice(11, 19).replace(/:/g, '');
      var name = 'session-' + stamp + '-' + String((++localReqSeq) % 100);
      var target = activeSessionWid();
      submitOp({ type: 'control', command: { op: 'session_new', name: name } }, target)
        .then(function (res) {
          if (!res.ok) {
            var d = res.data && res.data.error ? res.data.error.detail : '';
            showError(d || ('Failed to create session (HTTP ' + res.status + ')'));
            return;
          }
          pollForNewSession(known, name, 10);
        });
    });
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
      { label: '/new', hint: 'session', run: createNewSession },
      { label: '/home', hint: 'view', run: function () { window.location.href = '/'; } },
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
    paletteList.textContent = '';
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
    } else if (t.hasAttribute('data-new-session')) {
      createNewSession();
    } else if (t.hasAttribute('data-clear-error')) {
      clearError();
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
      }).then(function (r) { if (r.ok) window.location.reload(); else showError('Approve failed'); });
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
      }).then(function (r) { if (r.ok) window.location.reload(); else showError('Approve failed'); });
    } else if (t.hasAttribute('data-reject')) {
      submitOp({
        type: 'resolve_park',
        turn_id: Number(t.getAttribute('data-reject')),
        expected_seq: Number(t.getAttribute('data-seq')),
        approved: false
      }).then(function (r) { if (r.ok) window.location.reload(); else showError('Deny failed'); });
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
    submitOp({ type: 'abort_turn', turn_id: Number(activeTurnId || 0) });
  });
  if (composerForm && inputEl) {
    inputEl.addEventListener('keydown', function (e) {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        if (composerForm.requestSubmit) composerForm.requestSubmit();
        else composerForm.dispatchEvent(new Event('submit', { cancelable: true }));
      }
    });
    composerForm.addEventListener('submit', function (e) {
      e.preventDefault();
      var txt = inputEl.value.trim();
      if (!txt) return;
      clearError();
      if (activeAnchor) txt = activeAnchor + ' ' + txt;
      inputEl.value = '';
      activeAnchor = '';
      if (anchorBar) anchorBar.hidden = true;
      appendUserMessage(txt);
      setStatus('sending');
      var kind = activeLane === 'steer'
        ? { type: 'steer', text: txt }
        : activeLane === 'followup'
          ? { type: 'followup', text: txt }
          : { type: 'new_turn', text: txt };
      submitOp(kind).then(function (res) {
        if (!res.ok) {
          var detail = res.data && res.data.error ? res.data.error.detail : '';
          showError(detail || ('Send failed (HTTP ' + res.status + ')'));
          setStatus('error');
          return;
        }
        loadSessions();
      });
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

  if (!isHome) {
    try {
      var es = new EventSource('/api/v1/events?work_item_id=' + encodeURIComponent(wid) + '&since_seq=' + cursorSeq);
      es.onopen = function () {
        if (connLed) connLed.className = 'led led-ok';
      };
      es.onerror = function () {
        if (connLed) connLed.className = 'led led-warn';
      };
      es.addEventListener('surface', function (ev) {
        try { handleSurfaceEvent(JSON.parse(ev.data)); } catch (_) {}
      });
      es.addEventListener('wakeup', function () {
        var dot = document.getElementById('wb-diff-dot');
        if (dot) dot.hidden = false;
        window.location.reload();
      });
      es.addEventListener('resync', function () { window.location.reload(); });
    } catch (_) {}
  }

  renderAllMarkdown();
  scrollToBottom(true);
  loadSessions();
  collectObservedFiles();
})();
