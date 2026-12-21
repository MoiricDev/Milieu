/* Milieu Workbench client driven by pure Sans-I/O MilieuSM state machines (zero inline styles). */
(function () {
  'use strict';

  var SM = window.MilieuSM;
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

  var savedTheme = 'dark';
  try { savedTheme = localStorage.getItem('milieu-theme') || 'dark'; } catch (_) {}
  if (savedTheme !== 'dark' && savedTheme !== 'warm-light') savedTheme = 'dark';

  var state = SM.createInitialState({
    view: root.getAttribute('data-view') || 'session',
    wid: root.getAttribute('data-work-item-id') || '1',
    turnStatus: root.getAttribute('data-turn-status') || 'idle',
    theme: savedTheme
  });
  var cursorSeq = Number(root.getAttribute('data-cursor-seq') || '0');
  var observedFiles = new Set();
  var activeAnchor = '';
  var lastSessions = [];
  var lastModels = [];
  var activeModelId = '';
  var localReqSeq = 0;
  var hadDisconnect = false;

  var activeArticle = null;
  var activeTurnId = null;
  var activeRawText = '';
  var activeRawReasoning = '';

  function dispatch(action) {
    state = SM.reduce(state, action);
    syncChrome();
    return state;
  }

  function syncChrome() {
    root.setAttribute('data-theme', state.theme);
    try { localStorage.setItem('milieu-theme', state.theme); } catch (_) {}
    document.querySelectorAll('[data-theme-toggle]').forEach(function (b) {
      b.textContent = state.theme === 'dark' ? 'Obsidian' : 'Paper';
    });
    document.querySelectorAll('[data-theme-set]').forEach(function (b) {
      var on = b.getAttribute('data-theme-set') === state.theme;
      b.classList.toggle('is-active', on);
      b.setAttribute('aria-pressed', on ? 'true' : 'false');
    });
    var metaTheme = document.querySelector('meta[name="theme-color"]');
    if (metaTheme) {
      var panelBg = getComputedStyle(root).getPropertyValue('--bg-panel').trim();
      if (panelBg) metaTheme.setAttribute('content', panelBg);
    }
    if (errorBar && errorTxt) {
      errorTxt.textContent = state.error;
      errorBar.hidden = !state.error;
    }
    if (statusLabel) statusLabel.textContent = state.turnStatus;
    if (turnStateEl) turnStateEl.textContent = state.turnStatus;
    if (stopBtn) stopBtn.hidden = !state.showStop;
    if (connLed) {
      connLed.className = 'led ' + (state.connState === 'reconnecting' ? 'led-warn' : (state.parked ? 'led-warn' : 'led-ok'));
    }
    document.querySelectorAll('[data-lane]').forEach(function (b) {
      b.classList.toggle('is-active', b.getAttribute('data-lane') === state.lane);
    });
    document.querySelectorAll('[data-new-session]').forEach(function (b) {
      var busy = state.sessionOp === 'creating';
      b.disabled = busy;
      if (busy) {
        if (!b.getAttribute('data-orig-label')) b.setAttribute('data-orig-label', b.textContent);
        b.textContent = 'Creating…';
      } else if (b.getAttribute('data-orig-label')) {
        b.textContent = b.getAttribute('data-orig-label');
      }
    });
    document.querySelectorAll('[data-setting-status]').forEach(function (el) {
      el.textContent = state.settingNotice;
    });
    document.querySelectorAll('[data-nobars-wrap]').forEach(function (el) {
      var show = state.posturePending === 'no-bars' || state.confirmedNobars;
      el.hidden = !show;
    });
    document.querySelectorAll('[data-confirm-nobars]').forEach(function (cb) {
      cb.checked = state.confirmedNobars;
    });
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
    return act ? String(act.work_item_id) : state.wid;
  }

  function postJson(url, payload) {
    return fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(payload)
    }).then(function (r) {
      return r.json().catch(function () { return {}; }).then(function (data) {
        return { ok: r.ok && data.ok !== false, status: r.status, data: data };
      });
    }).catch(function (err) {
      return { ok: false, status: 0, data: { error: { detail: String(err) } } };
    });
  }

  function submitOp(kindObj, targetWidOverride) {
    var target = targetWidOverride ? String(targetWidOverride) : state.wid;
    var payload = { request_id: nextReqId(), work_item_id: target, kind: kindObj };
    return postJson('/api/v1/submit', payload).then(function (res) {
      if (res.ok) return res;
      var code = res.data && res.data.error ? res.data.error.code : '';
      if (code === 'inactive_work_item') {
        return postJson('/api/v1/sessions/switch', { work_item_id: target }).then(function (sw) {
          if (!sw.ok) return sw;
          payload.request_id = nextReqId();
          return postJson('/api/v1/submit', payload);
        });
      }
      return res;
    });
  }

  function errDetail(res, fallback) {
    return (res.data && res.data.error && res.data.error.detail) || (fallback + ' (HTTP ' + res.status + ')');
  }

  function appendInlineMd(parent, text) {
    var re = /(`[^`\n]+`|\*\*[^*\n]+\*\*|\[[^\]\n]+\]\(https?:\/\/[^\s)]+\)|\*[^*\s\n](?:[^*\n]*[^*\s\n])?\*)/g;
    var last = 0;
    var m;
    while ((m = re.exec(text)) !== null) {
      if (m.index > last) parent.appendChild(document.createTextNode(text.slice(last, m.index)));
      var tok = m[0];
      if (tok.startsWith('`')) {
        var code = document.createElement('code');
        code.textContent = tok.slice(1, -1);
        parent.appendChild(code);
      } else if (tok.startsWith('**')) {
        var strong = document.createElement('strong');
        appendInlineMd(strong, tok.slice(2, -2));
        parent.appendChild(strong);
      } else if (tok.startsWith('[')) {
        var lm = /^\[([^\]\n]+)\]\((https?:\/\/[^\s)]+)\)$/.exec(tok);
        if (lm) {
          var a = document.createElement('a');
          a.href = lm[2];
          a.target = '_blank';
          a.rel = 'noopener noreferrer';
          appendInlineMd(a, lm[1]);
          parent.appendChild(a);
        } else {
          parent.appendChild(document.createTextNode(tok));
        }
      } else {
        var em = document.createElement('em');
        appendInlineMd(em, tok.slice(1, -1));
        parent.appendChild(em);
      }
      last = re.lastIndex;
    }
    if (last < text.length) parent.appendChild(document.createTextNode(text.slice(last)));
  }

  function isTableSep(line) {
    return /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(line || '');
  }

  function splitTableRow(line) {
    return String(line || '').trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map(function (c) {
      return c.trim();
    });
  }

  function isTableStart(lines, idx) {
    return idx + 1 < lines.length && lines[idx].indexOf('|') !== -1 && isTableSep(lines[idx + 1]);
  }

  function isBlockStart(lines, idx) {
    var line = lines[idx];
    var trimmed = line.trim();
    return !trimmed
      || trimmed.startsWith('```')
      || /^#{1,4}\s+/.test(trimmed)
      || /^\s*([-*_])\1{2,}\s*$/.test(line)
      || /^\s*>\s?/.test(line)
      || /^\s*[-*]\s+/.test(line)
      || /^\s*\d+\.\s+/.test(line)
      || isTableStart(lines, idx);
  }

  function formatMarkdown(raw) {
    var frag = document.createDocumentFragment();
    var lines = String(raw || '').replace(/\r\n/g, '\n').split('\n');
    var i = 0;
    while (i < lines.length) {
      var line = lines[i];
      var trimmed = line.trim();
      var hm;
      if (!trimmed) {
        i += 1;
      } else if (trimmed.startsWith('```')) {
        var codeLines = [];
        i += 1;
        while (i < lines.length && !lines[i].trim().startsWith('```')) { codeLines.push(lines[i]); i += 1; }
        i += 1;
        var pre = document.createElement('pre');
        var codeEl = document.createElement('code');
        codeEl.textContent = codeLines.join('\n');
        pre.appendChild(codeEl);
        frag.appendChild(pre);
      } else if ((hm = /^(#{1,4})\s+(.+)$/.exec(trimmed))) {
        var isTop = hm[1].length <= 2;
        var h = document.createElement(isTop ? 'h2' : 'h3');
        h.className = isTop ? 'md-h' : 'md-h3';
        appendInlineMd(h, hm[2]);
        frag.appendChild(h);
        i += 1;
      } else if (/^\s*([-*_])\1{2,}\s*$/.test(line)) {
        var hr = document.createElement('hr');
        hr.className = 'md-hr';
        frag.appendChild(hr);
        i += 1;
      } else if (isTableStart(lines, i)) {
        var wrap = document.createElement('div');
        wrap.className = 'md-table-wrap';
        var tbl = document.createElement('table');
        tbl.className = 'md-table';
        var thead = document.createElement('thead');
        var hrRow = document.createElement('tr');
        splitTableRow(lines[i]).forEach(function (cell) {
          var th = document.createElement('th');
          appendInlineMd(th, cell);
          hrRow.appendChild(th);
        });
        thead.appendChild(hrRow);
        tbl.appendChild(thead);
        i += 2;
        var tbody = document.createElement('tbody');
        while (i < lines.length && lines[i].trim() && lines[i].indexOf('|') !== -1) {
          var tr = document.createElement('tr');
          splitTableRow(lines[i]).forEach(function (cell) {
            var td = document.createElement('td');
            appendInlineMd(td, cell);
            tr.appendChild(td);
          });
          tbody.appendChild(tr);
          i += 1;
        }
        tbl.appendChild(tbody);
        wrap.appendChild(tbl);
        frag.appendChild(wrap);
      } else if (/^\s*>\s?/.test(line)) {
        var bq = document.createElement('blockquote');
        bq.className = 'md-quote';
        var qLines = [];
        while (i < lines.length && /^\s*>\s?/.test(lines[i])) {
          qLines.push(lines[i].replace(/^\s*>\s?/, ''));
          i += 1;
        }
        qLines.forEach(function (ql, idx) {
          if (idx > 0) bq.appendChild(document.createElement('br'));
          appendInlineMd(bq, ql);
        });
        frag.appendChild(bq);
      } else if (/^\s*[-*]\s+/.test(line)) {
        var ul = document.createElement('ul');
        while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
          var li = document.createElement('li');
          appendInlineMd(li, lines[i].replace(/^\s*[-*]\s+/, ''));
          ul.appendChild(li);
          i += 1;
        }
        frag.appendChild(ul);
      } else if (/^\s*\d+\.\s+/.test(line)) {
        var ol = document.createElement('ol');
        while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
          var oli = document.createElement('li');
          appendInlineMd(oli, lines[i].replace(/^\s*\d+\.\s+/, ''));
          ol.appendChild(oli);
          i += 1;
        }
        frag.appendChild(ol);
      } else {
        var pLines = [];
        while (i < lines.length && !isBlockStart(lines, i)) {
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
    var empty = streamEl ? streamEl.querySelector('.wb-empty') : null;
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
    return art;
  }

  function ensureStreamingArticle(turnId) {
    if (!streamEl) return null;
    if (activeArticle && String(activeTurnId) === String(turnId)) return activeArticle;
    removeEmptyBanner();
    var existing = streamEl.querySelector('.msg-asst[data-streaming="true"]');
    if (existing) { activeArticle = existing; activeTurnId = turnId; return existing; }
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

  function sealStreamingArticle() {
    if (!activeArticle) {
      var found = streamEl ? streamEl.querySelector('.msg-asst[data-streaming="true"]') : null;
      if (!found) return;
      activeArticle = found;
      var bodyExisting = found.querySelector('[data-role="body"]');
      activeRawText = bodyExisting ? (bodyExisting.textContent || '') : '';
    }
    var body = activeArticle.querySelector('[data-role="body"]');
    if (body) { body.textContent = ''; body.appendChild(formatMarkdown(activeRawText)); body.setAttribute('data-md-done', '1'); }
    var hdr = activeArticle.querySelector('.meta');
    if (hdr) hdr.textContent = 'Assistant';
    var thSum = activeArticle.querySelector('[data-role="thinking"] summary span');
    if (thSum) thSum.textContent = 'Thought';
    activeArticle.removeAttribute('data-streaming');
    activeArticle = null;
    activeTurnId = null;
    activeRawText = '';
    activeRawReasoning = '';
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
      sum.appendChild(glyph); sum.appendChild(name); sum.appendChild(prev);
      var det = document.createElement('div');
      det.className = 'tool-detail mono meta';
      det.setAttribute('data-role', 'detail');
      card.appendChild(sum); card.appendChild(det);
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
    dispatch({ type: 'SSE_EVENT', event: p });
    var kind = p.type || '';
    if (kind === 'turn_started') {
      ensureStreamingArticle(p.turn_id);
    } else if (kind === 'reasoning_delta' && p.delta) {
      var artR = ensureStreamingArticle(p.turn_id);
      if (artR) {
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
          th.appendChild(s); th.appendChild(d);
          artR.insertBefore(th, artR.querySelector('[data-role="body"]') || null);
        }
        var det = th.querySelector('.tool-detail');
        if (det) det.textContent = activeRawReasoning;
        scrollToBottom(false);
      }
    } else if (kind === 'text_delta' && p.delta) {
      var artT = ensureStreamingArticle(p.turn_id);
      if (artT) {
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
      var topEl = document.getElementById('wb-top-telemetry');
      var tok = state.telemetry.tokens != null ? state.telemetry.tokens : 0;
      var kv = state.telemetry.kvPct != null ? state.telemetry.kvPct : 0;
      if (tEl) tEl.textContent = String(tok);
      if (kEl) kEl.textContent = String(kv) + '%';
      if (cEl && state.telemetry.costUusd != null) cEl.textContent = '$' + (state.telemetry.costUusd / 1000000).toFixed(4);
      if (topEl) topEl.textContent = tok + ' tok · KV ' + kv + '%';
    } else if (kind === 'turn_done' || kind === 'turn_stopped') {
      sealStreamingArticle();
      loadSessions();
    } else if (kind === 'control_applied') {
      loadSessions();
      loadModels();
    } else if (kind === 'turn_parked') {
      var dot = document.getElementById('wb-diff-dot');
      if (dot) dot.hidden = false;
      window.location.reload();
    }
  }

  function shortId(raw) {
    var s = String(raw);
    return s.length > 10 ? s.slice(0, 4) + '…' + s.slice(-4) : s;
  }

  function renderSessions() {
    var countEl = document.getElementById('wb-sess-count');
    if (countEl) countEl.textContent = String(lastSessions.length);
    [
      { id: 'wb-sessions-list', empty: 'No sessions yet.', active: true },
      { id: 'wb-mobile-sessions', empty: 'No sessions yet.', active: true },
      { id: 'wb-home-sessions', empty: 'No sessions yet.', active: false },
      { id: 'wb-runs-list', empty: 'No runs yet.', active: true },
      { id: 'wb-mobile-runs', empty: 'No runs yet.', active: true }
    ].forEach(function (t) {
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
      lastSessions.forEach(function (s) {
        var link = document.createElement('a');
        link.href = '/?work_item_id=' + encodeURIComponent(String(s.work_item_id));
        var isAct = t.active && state.view !== 'home' && String(s.work_item_id) === state.wid;
        link.className = 'sess-row' + (isAct ? ' is-active' : '');
        var ledCls = s.turn_status === 'parked' ? 'led-warn' : (s.turn_status === 'active' ? 'led-ok' : 'led-muted');
        var info = document.createElement('span');
        info.className = 'sess-info';
        var nm = document.createElement('span');
        nm.className = 'sess-name';
        nm.textContent = s.name || ('session-' + shortId(s.work_item_id));
        var mt = document.createElement('span');
        mt.className = 'meta mono num';
        mt.textContent = '#' + shortId(s.work_item_id) + ' · ' + (s.turn_status || 'idle');
        info.appendChild(nm); info.appendChild(mt);
        var led = document.createElement('span');
        led.className = 'led ' + ledCls;
        link.appendChild(info); link.appendChild(led);
        el.appendChild(link);
      });
    });
  }

  function loadSessions() {
    return fetch('/api/v1/sessions')
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (data) {
          lastSessions = Array.isArray(data.sessions) ? data.sessions : ((data.result && Array.isArray(data.result.sessions)) ? data.result.sessions : []);
          renderSessions();
        }
        return lastSessions;
      })
      .catch(function () { return lastSessions; });
  }

  function renderModels() {
    document.querySelectorAll('[data-setting="model"]').forEach(function (sel) {
      sel.textContent = '';
      if (!lastModels.length) {
        var opt0 = document.createElement('option');
        opt0.value = '';
        opt0.textContent = 'No models reported';
        sel.appendChild(opt0);
        return;
      }
      lastModels.forEach(function (m) {
        var opt = document.createElement('option');
        opt.value = m.model_id;
        var label = String(m.display_name || m.model_id).split('/').pop();
        if (m.context_window) label += ' (' + Math.round(m.context_window / 1024) + 'k)';
        opt.textContent = label;
        opt.selected = m.model_id === activeModelId;
        sel.appendChild(opt);
      });
    });
  }

  function loadModels() {
    return fetch('/api/v1/models')
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (data && Array.isArray(data.models)) {
          lastModels = data.models;
          activeModelId = data.active_model_id || '';
          renderModels();
        }
      })
      .catch(function () {});
  }

  function createNewSession() {
    if (state.sessionOp !== 'idle') return;
    dispatch({ type: 'SESSION_CREATE_START' });
    postJson('/api/v1/sessions/new', {}).then(function (res) {
      if (!res.ok || !res.data || !res.data.work_item_id) {
        dispatch({ type: 'SESSION_CREATE_ERR', message: errDetail(res, 'Failed to create session') });
        return;
      }
      dispatch({ type: 'SESSION_CREATE_OK', wid: res.data.work_item_id });
      window.location.href = '/?work_item_id=' + encodeURIComponent(String(res.data.work_item_id));
    });
  }

  function applySetting(setting, value) {
    dispatch({ type: 'SETTING_APPLY_START', setting: setting, value: value });
    if (setting === 'posture' && value === 'no-bars' && !state.confirmedNobars) return;
    var cmd;
    if (setting === 'model') cmd = { op: 'switch_model', model_id: value };
    else if (setting === 'reasoning') cmd = { op: 'set_reasoning', effort: value };
    else if (setting === 'posture') cmd = { op: 'set_posture', posture: value, confirmed_nobars: value === 'no-bars' && state.confirmedNobars };
    else return;

    document.querySelectorAll('[data-setting="' + setting + '"]').forEach(function (el) { el.value = value; });
    submitOp({ type: 'control', command: cmd }, activeSessionWid()).then(function (res) {
      if (!res.ok) dispatch({ type: 'SETTING_APPLY_ERR', message: errDetail(res, 'Failed to update ' + setting) });
      else {
        if (setting === 'model') activeModelId = value;
        dispatch({ type: 'SETTING_APPLY_OK', notice: 'Saved ' + setting + ': ' + value.split('/').pop() });
      }
    });
  }

  function openSingleDialog(id) {
    document.querySelectorAll('dialog[open]').forEach(function (d) { if (d.id !== id && d.close) d.close(); });
    var dlg = document.getElementById(id);
    if (!dlg || !dlg.showModal) return;
    if (id === 'dlg-palette') { collectObservedFiles(); renderPalette(); }
    if (id === 'dlg-inspector') {
      var src = document.querySelector('[data-ipanel="trace"]');
      var dst = document.getElementById('wb-mobile-trace');
      if (src && dst) dst.innerHTML = src.innerHTML;
    }
    if (id === 'dlg-sessions' || id === 'dlg-runs') loadSessions();
    if (id === 'dlg-settings') loadModels();
    dispatch({ type: 'DIALOG_OPEN', id: id });
    dlg.showModal();
  }

  function collectObservedFiles() {
    document.querySelectorAll('[data-steer-anchor]').forEach(function (el) {
      var clean = (el.getAttribute('data-steer-anchor') || '').split(':L')[0];
      if (clean.startsWith('@')) observedFiles.add(clean);
    });
  }

  function renderPalette() {
    if (!paletteList) return;
    var q = paletteIn ? paletteIn.value.trim().toLowerCase() : '';
    var items = [
      { label: '/new', hint: 'session', run: createNewSession },
      { label: '/home', hint: 'view', run: function () { window.location.href = '/'; } },
      { label: '/settings', hint: 'dialog', run: function () { openSingleDialog('dlg-settings'); } },
      { label: '/steer', hint: 'lane', run: function () { dispatch({ type: 'SET_LANE', lane: 'steer' }); } },
      { label: '/immediate', hint: 'lane', run: function () { dispatch({ type: 'SET_LANE', lane: 'immediate' }); } },
      { label: '/followup', hint: 'lane', run: function () { dispatch({ type: 'SET_LANE', lane: 'followup' }); } },
      { label: '/theme', hint: 'toggle', run: function () { dispatch({ type: 'SET_THEME', theme: state.theme === 'dark' ? 'warm-light' : 'dark' }); } }
    ];
    observedFiles.forEach(function (f) {
      items.push({ label: f, hint: 'file', run: function () { if (inputEl) { inputEl.value = (inputEl.value ? inputEl.value + ' ' : '') + f + ' '; inputEl.focus(); } } });
    });
    paletteList.textContent = '';
    items.filter(function (it) { return !q || it.label.toLowerCase().includes(q); }).forEach(function (it) {
      var b = document.createElement('button');
      b.type = 'button'; b.className = 'palette-item';
      var l = document.createElement('span'); l.className = 'mono'; l.textContent = it.label;
      var h = document.createElement('span'); h.className = 'meta mono'; h.textContent = it.hint;
      b.appendChild(l); b.appendChild(h);
      b.addEventListener('click', function () {
        var d = document.getElementById('dlg-palette');
        if (d && d.close) d.close();
        dispatch({ type: 'DIALOG_CLOSE', id: 'dlg-palette' });
        it.run();
      });
      paletteList.appendChild(b);
    });
  }

  document.addEventListener('change', function (e) {
    var t = e.target;
    if (!t) return;
    if (t.hasAttribute('data-confirm-nobars')) {
      dispatch({ type: 'SETTING_CONFIRM_NOBARS', checked: t.checked });
      if (t.checked && state.posturePending === 'no-bars') applySetting('posture', 'no-bars');
    } else if (t.hasAttribute('data-setting')) {
      applySetting(t.getAttribute('data-setting'), t.value);
    }
  });

  document.addEventListener('click', function (e) {
    var t = e.target.closest('button, [data-steer-anchor]');
    if (!t) return;
    if (t.hasAttribute('data-theme-toggle')) {
      dispatch({ type: 'SET_THEME', theme: state.theme === 'dark' ? 'warm-light' : 'dark' });
    } else if (t.hasAttribute('data-theme-set')) {
      dispatch({ type: 'SET_THEME', theme: t.getAttribute('data-theme-set') });
    } else if (t.hasAttribute('data-new-session')) {
      createNewSession();
    } else if (t.hasAttribute('data-clear-error')) {
      dispatch({ type: 'CLEAR_ERROR' });
    } else if (t.hasAttribute('data-lane')) {
      dispatch({ type: 'SET_LANE', lane: t.getAttribute('data-lane') });
    } else if (t.hasAttribute('data-compact-zone2')) {
      var pct = Number(t.getAttribute('data-compact-zone2') || '50');
      dispatch({ type: 'SETTING_APPLY_START', setting: 'compact', value: String(pct) });
      submitOp({ type: 'control', command: { op: 'compact_zone2', target_pct: pct } }, activeSessionWid()).then(function (r) {
        if (r.ok) dispatch({ type: 'SETTING_APPLY_OK', notice: 'Compacted context' });
        else dispatch({ type: 'SETTING_APPLY_ERR', message: errDetail(r, 'Compact failed') });
      });
    } else if (t.hasAttribute('data-undo-turn')) {
      dispatch({ type: 'SETTING_APPLY_START', setting: 'undo', value: '1' });
      submitOp({ type: 'control', command: { op: 'undo_turn' } }, activeSessionWid()).then(function (r) {
        if (r.ok) window.location.reload();
        else dispatch({ type: 'SETTING_APPLY_ERR', message: errDetail(r, 'Undo failed') });
      });
    } else if (t.hasAttribute('data-itab')) {
      var tab = t.getAttribute('data-itab');
      if (tab === 'settings') loadModels();
      document.querySelectorAll('[data-itab]').forEach(function (b) {
        var on = b.getAttribute('data-itab') === tab;
        b.classList.toggle('is-active', on);
        b.setAttribute('aria-selected', on ? 'true' : 'false');
      });
      document.querySelectorAll('[data-ipanel]').forEach(function (p) { p.hidden = p.getAttribute('data-ipanel') !== tab; });
    } else if (t.hasAttribute('data-mtab')) {
      var mode = t.getAttribute('data-mtab');
      if (state.view === 'home' && mode === 'stream') {
        if (lastSessions.length) window.location.href = '/?work_item_id=' + encodeURIComponent(activeSessionWid());
        else openSingleDialog('dlg-sessions');
        return;
      }
      dispatch({ type: 'MOBILE_TAB_SELECT', tab: mode });
      document.querySelectorAll('[data-mtab]').forEach(function (b) { b.classList.toggle('is-active', b.getAttribute('data-mtab') === mode); });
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
      openSingleDialog(t.getAttribute('data-open-dialog'));
    } else if (t.hasAttribute('data-close-dialog')) {
      var cid = t.getAttribute('data-close-dialog');
      var cdlg = document.getElementById(cid);
      if (cdlg && cdlg.close) cdlg.close();
      dispatch({ type: 'DIALOG_CLOSE', id: cid });
    } else if (t.hasAttribute('data-clear-anchor')) {
      activeAnchor = '';
      if (anchorBar) anchorBar.hidden = true;
    } else if (t.hasAttribute('data-steer-anchor')) {
      activeAnchor = t.getAttribute('data-steer-anchor') || '';
      if (anchorTxt && anchorBar) { anchorTxt.textContent = activeAnchor; anchorBar.hidden = false; }
      dispatch({ type: 'SET_LANE', lane: 'steer' });
      if (inputEl) inputEl.focus();
    } else if (t.hasAttribute('data-approve')) {
      submitOp({ type: 'resolve_park', turn_id: Number(t.getAttribute('data-approve')), expected_seq: Number(t.getAttribute('data-seq')), approved: true, approved_digest: t.getAttribute('data-digest') || '', scope: 'once' }).then(function (r) {
        if (r.ok) window.location.reload(); else dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(r, 'Approve failed') });
      });
    } else if (t.hasAttribute('data-approve-session')) {
      var sc = t.getAttribute('data-scope');
      if (!sc) return;
      submitOp({ type: 'resolve_park', turn_id: Number(t.getAttribute('data-approve-session')), expected_seq: Number(t.getAttribute('data-seq')), approved: true, approved_digest: t.getAttribute('data-digest') || '', scope: sc }).then(function (r) {
        if (r.ok) window.location.reload(); else dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(r, 'Approve failed') });
      });
    } else if (t.hasAttribute('data-reject')) {
      submitOp({ type: 'resolve_park', turn_id: Number(t.getAttribute('data-reject')), expected_seq: Number(t.getAttribute('data-seq')), approved: false }).then(function (r) {
        if (r.ok) window.location.reload(); else dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(r, 'Deny failed') });
      });
    } else if (t.hasAttribute('data-hunk-prev') || t.hasAttribute('data-hunk-next')) {
      var deck = t.closest('[data-hunk-deck]');
      if (!deck) return;
      var count = Number(deck.getAttribute('data-hunk-count') || '1');
      var idx = Number(deck.getAttribute('data-hunk-idx') || '0');
      var next = t.hasAttribute('data-hunk-next') ? (idx + 1) % count : (idx - 1 + count) % count;
      deck.setAttribute('data-hunk-idx', String(next));
      deck.querySelectorAll('[data-hunk-slide]').forEach(function (s) { s.hidden = Number(s.getAttribute('data-hunk-slide')) !== next; });
      var ctr = deck.querySelector('[data-hunk-counter]');
      if (ctr) ctr.textContent = (next + 1) + ' / ' + count;
    }
  });

  if (paletteIn) paletteIn.addEventListener('input', renderPalette);
  if (stopBtn) stopBtn.addEventListener('click', function () {
    submitOp({ type: 'abort_turn', turn_id: Number(activeTurnId || 0) }).then(function (r) {
      if (!r.ok) dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(r, 'Stop failed') });
    });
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
      if (!txt || state.turnOp === 'sending') return;
      if (activeAnchor) txt = activeAnchor + ' ' + txt;
      inputEl.value = ''; activeAnchor = '';
      if (anchorBar) anchorBar.hidden = true;
      var laneSent = state.lane;
      var optMsg = appendUserMessage(txt);
      dispatch({ type: 'TURN_SUBMIT_START' });
      var kind = laneSent === 'steer' ? { type: 'steer', text: txt } : (laneSent === 'followup' ? { type: 'followup', text: txt } : { type: 'new_turn', text: txt });
      submitOp(kind).then(function (res) {
        if (!res.ok) {
          if (optMsg && optMsg.parentNode) optMsg.parentNode.removeChild(optMsg);
          inputEl.value = txt;
          dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(res, 'Send failed') });
          return;
        }
        dispatch({ type: 'TURN_SUBMIT_OK', lane: laneSent });
        loadSessions();
      });
    });
  }

  window.addEventListener('keydown', function (e) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      var dlg = document.getElementById('dlg-palette');
      if (dlg && dlg.open) { dlg.close(); dispatch({ type: 'DIALOG_CLOSE', id: 'dlg-palette' }); }
      else openSingleDialog('dlg-palette');
    }
  });

  if (!('closedBy' in HTMLDialogElement.prototype)) {
    document.querySelectorAll('dialog[closedby="any"]').forEach(function (dialog) {
      dialog.addEventListener('click', function (ev) {
        if (ev.target !== dialog) return;
        var r = dialog.getBoundingClientRect();
        if (ev.clientY < r.top || ev.clientY > r.bottom || ev.clientX < r.left || ev.clientX > r.right) {
          dialog.close();
          dispatch({ type: 'DIALOG_CLOSE', id: dialog.id });
        }
      });
    });
  }

  if (state.view !== 'home') {
    try {
      var es = new EventSource('/api/v1/events?work_item_id=' + encodeURIComponent(state.wid) + '&since_seq=' + cursorSeq);
      es.onopen = function () {
        if (hadDisconnect) { window.location.reload(); return; }
        dispatch({ type: 'SSE_CONN_STATE', state: 'open' });
      };
      es.onerror = function () {
        hadDisconnect = true;
        dispatch({ type: 'SSE_CONN_STATE', state: 'reconnecting' });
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

  syncChrome();
  renderAllMarkdown();
  scrollToBottom(true);
  loadSessions();
  loadModels();
  collectObservedFiles();
})();
