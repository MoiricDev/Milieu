/* Milieu Workbench client driven by pure Sans-I/O MilieuSM state machines (zero inline styles). */
(function () {
  'use strict';

  if ('serviceWorker' in navigator) {
    navigator.serviceWorker.register('/sw.js').catch(function () {});
  }

  var SM = window.MilieuSM;
  var root = document.documentElement;
  var streamEl = document.getElementById('wb-stream');
  var diffViewEl = document.getElementById('wb-diff-view');
  var inputEl = document.getElementById('wb-input');
  var sendBtn = document.getElementById('wb-send-btn');
  var composerForm = document.getElementById('wb-composer');
  var homeForm = document.getElementById('wb-home-composer');
  var homeInput = document.getElementById('wb-home-input');
  var homeSendBtn = document.getElementById('wb-home-send');
  var stopBtn = document.getElementById('wb-stop-btn');
  var anchorBar = document.getElementById('wb-steer-anchor');
  var anchorTxt = document.getElementById('wb-steer-anchor-txt');
  var errorBar = document.getElementById('wb-error-banner');
  var errorTxt = document.getElementById('wb-error-txt');
  var inactiveBar = document.getElementById('wb-inactive-banner');
  var paletteIn = document.getElementById('wb-palette-in');
  var paletteList = document.getElementById('wb-palette-list');
  var connLed = document.getElementById('wb-conn-led');
  var statusLabel = document.getElementById('wb-status-label');
  var parkBadge = document.getElementById('wb-park-badge');
  var mobileTitleEl = document.getElementById('wb-mobile-title');

  var savedTheme = 'dark';
  try { savedTheme = localStorage.getItem('milieu-theme') || root.getAttribute('data-theme') || 'dark'; } catch (_) {}
  if (savedTheme !== 'dark' && savedTheme !== 'warm-light') savedTheme = 'dark';

  var widInit = root.getAttribute('data-work-item-id') || '1';
  var initTel = {
    tokens: root.getAttribute('data-tokens'),
    kvPct: root.getAttribute('data-kv-pct'),
    costUusd: root.getAttribute('data-cost-uusd')
  };
  if (!initTel.tokens && !initTel.kvPct && !initTel.costUusd) {
    try {
      var cachedTel = JSON.parse(sessionStorage.getItem('milieu-tel-' + widInit) || 'null');
      if (cachedTel) initTel = cachedTel;
    } catch (_) {}
  }

  var state = SM.createInitialState({
    view: root.getAttribute('data-view') || 'session',
    wid: widInit,
    turnStatus: root.getAttribute('data-turn-status') || 'idle',
    activeTurnId: root.getAttribute('data-active-turn-id'),
    hasTurns: root.getAttribute('data-has-turns') === '1',
    modelId: root.getAttribute('data-model-id') || '',
    reasoning: root.getAttribute('data-reasoning') || 'auto',
    posture: root.getAttribute('data-posture') || 'ask-edits',
    telemetry: initTel,
    theme: savedTheme
  });
  var cursorSeq = Number(root.getAttribute('data-cursor-seq') || '0');
  var streamEpoch = root.getAttribute('data-stream-epoch') || '';
  var observedFiles = new Set();
  var activeAnchor = '';
  var lastSessions = [];
  var lastModels = [];
  var sessFilterQuery = '';
  var sessFilterCat = 'all';
  var modelsLoaded = false;
  var modelsLoadFailed = false;
  var lastConfirmedSettings = {
    model: state.modelId,
    reasoning: state.reasoning,
    posture: state.posture
  };
  var settingAttemptSeq = 0;
  var lastRejectedSeq = 0;
  var sessionTitlesById = {};
  var sessionRuns = [];
  var sessionEvidence = [];
  var localReqSeq = 0;
  var undoTimer = null;
  var paletteIdx = 0;
  var paletteFiltered = [];
  var sseSource = null;
  var sseRetryTimer = null;
  var sseWatchdogTimer = null;
  var sseFailCount = 0;
  var lastSseActivityMs = Date.now();
  var snapshotSyncInFlight = false;
  var snapshotSyncPending = false;
  var modalStack = [];
  var modalReturnFocus = {};

  var activeArticle = streamEl ? streamEl.querySelector('.msg-asst[data-streaming="true"]') : null;
  var activeTurnId = state.activeTurnId;
  var activeRawText = '';
  var activeRawReasoning = '';
  var deltaLog = [];
  var committedCharOffset = 0;
  var liveMdRaf = null;
  var liveMdTimer = null;
  var lastLiveRenderMs = 0;
  var LIVE_MD_MIN_MS = 48;
  if (activeArticle) {
    var initBody = activeArticle.querySelector('[data-role="body"]');
    var initTh = activeArticle.querySelector('[data-role="thinking"] .tool-detail');
    activeRawText = initBody ? (initBody.textContent || '') : '';
    activeRawReasoning = initTh ? (initTh.textContent || '') : '';
    if (activeRawText) deltaLog.push({ turnId: activeTurnId, seq: cursorSeq, kind: 'text', text: activeRawText });
    if (activeRawReasoning) deltaLog.push({ turnId: activeTurnId, seq: cursorSeq, kind: 'reasoning', text: activeRawReasoning });
  }

  document.querySelectorAll('[data-sess-wid][data-sess-title]').forEach(function (el) {
    var w = el.getAttribute('data-sess-wid');
    var t = el.getAttribute('data-sess-title');
    if (w && t) sessionTitlesById[w] = t;
  });
  var initTitle = root.getAttribute('data-session-title');
  if (state.view !== 'home' && initTitle) sessionTitlesById[state.wid] = initTitle;

  var perfPanelVisible = true;
  try {
    perfPanelVisible = localStorage.getItem('milieu.perf_panel') !== 'hide';
  } catch (_) {}

  function applyPerfPanelPref() {
    document.querySelectorAll('[data-perf-tab="1"]').forEach(function (el) { el.hidden = !perfPanelVisible; });
    document.querySelectorAll('[data-perf-panel="1"]').forEach(function (el) {
      if (!perfPanelVisible) el.hidden = true;
    });
    document.querySelectorAll('[data-perf-panel-set]').forEach(function (b) {
      var on = (b.getAttribute('data-perf-panel-set') === 'show') === perfPanelVisible;
      b.classList.toggle('is-active', on);
      b.setAttribute('aria-pressed', on ? 'true' : 'false');
    });
    if (!perfPanelVisible) {
      var activeDesk = document.querySelector('[data-itab="perf"].is-active');
      if (activeDesk) {
        var tr = document.querySelector('[data-itab="trace"]');
        if (tr) tr.click();
      }
      var activeSheet = document.querySelector('[data-sheet-itab="perf"].is-active');
      if (activeSheet) {
        var str = document.querySelector('[data-sheet-itab="trace"]');
        if (str) str.click();
      }
    }
  }

  function makePerfRow(lbl, val) {
    var row = document.createElement('div');
    row.className = 'kv-row';
    var l = document.createElement('span');
    l.className = 'meta';
    l.textContent = lbl;
    var v = document.createElement('span');
    v.className = 'mono num';
    v.textContent = val;
    row.appendChild(l);
    row.appendChild(v);
    return row;
  }

  var traceModelsVisible = true;
  try {
    traceModelsVisible = localStorage.getItem('milieu.trace_models') !== 'hide';
  } catch (_) {}

  function applyTraceModelsPref() {
    document.querySelectorAll('[data-trace-models-body="1"]').forEach(function (el) {
      el.hidden = !traceModelsVisible;
    });
    document.querySelectorAll('[data-trace-models-toggle="1"]').forEach(function (b) {
      b.textContent = traceModelsVisible ? 'Hide' : 'Show';
      b.setAttribute('aria-expanded', traceModelsVisible ? 'true' : 'false');
    });
  }

  function formatLaneEconText(ln) {
    var hasKnownCost = ln.cost_known !== false && ln.cost_uusd != null;
    if (ln.input > 0 || ln.output > 0 || (hasKnownCost && ln.cost_uusd > 0) || ln.wall_ms > 0) {
      var kv = ln.input > 0 ? Math.min(100, Math.floor((ln.cached_read * 100) / ln.input)) : 0;
      return ln.input + ' in (' + kv + '% KV) · ' + ln.output + ' out · ' + formatCostUusd(hasKnownCost ? ln.cost_uusd : null) + ' · ' + (ln.wall_ms / 1000).toFixed(1) + 's';
    }
    return String(ln.origin || '') + ' · ' + String(ln.custody || '');
  }

  function compareLaneEconomics(a, b) {
    var di = Number(b.input || 0) - Number(a.input || 0);
    if (di !== 0) return di;
    var dl = String(a.lane || '').localeCompare(String(b.lane || ''));
    return dl !== 0 ? dl : String(a.model || '').localeCompare(String(b.model || ''));
  }

  var livePerfTurns = [];
  (function seedPerfTurnsFromDom() {
    var perfSeedEl = document.getElementById('wb-perf-body') || document.querySelector('.perf-root[data-perf-turns]');
    if (!perfSeedEl) return;
    var raw = perfSeedEl.getAttribute('data-perf-turns');
    if (!raw) return;
    try {
      var arr = JSON.parse(raw);
      if (Array.isArray(arr)) {
        arr.forEach(function (item) {
          if (item && typeof item === 'object') livePerfTurns.push(item);
        });
      }
    } catch (_) {}
  })();

  function renderPerfPanelFromTurns() {
    var seedEl = document.getElementById('wb-perf-body');
    if (seedEl) {
      try { seedEl.setAttribute('data-perf-turns', JSON.stringify(livePerfTurns)); } catch (_) {}
    }
    if (!livePerfTurns.length) {
      document.querySelectorAll('[data-trace-models-body="1"]').forEach(function (body) {
        body.textContent = '';
        var empty = document.createElement('span');
        empty.className = 'meta wb-empty-note';
        empty.textContent = 'No model economics recorded yet.';
        body.appendChild(empty);
      });
      document.querySelectorAll('[data-perf-panel="1"]').forEach(function (panel) {
        var target = panel.querySelector('.perf-root') || panel;
        target.textContent = '';
        var note = document.createElement('span');
        note.className = 'meta wb-empty-note';
        note.textContent = 'No turn telemetry recorded yet.';
        target.appendChild(note);
      });
      return;
    }
    var tIn = 0, tCached = 0, tOut = 0, tReas = 0, tVis = 0, tWall = 0, tCost = 0, tCostKnown = false, tCalls = 0, tErr = 0, tBytes = 0;
    var tPgLocal = 0, tPgWeb = 0;
    var toolMap = {};
    var laneMap = {};
    livePerfTurns.forEach(function (j) {
      var tk = j.tokens || {};
      var tm = j.timing || {};
      var tl = j.tools || {};
      var pg = j.pre_ground || {};
      tIn += Number(tk.input || 0);
      tCached += Number(tk.cached_read || 0);
      tOut += Number(tk.output || 0);
      tReas += Number(tk.reasoning || 0);
      tVis += Number(tk.visible_output || 0);
      tWall += Number(tm.wall_ms || 0);
      if (j.pricing_known !== false && j.cost_uusd != null && !Number.isNaN(Number(j.cost_uusd))) {
        tCost += Number(j.cost_uusd);
        tCostKnown = true;
      }
      tCalls += Number(tl.calls || 0);
      tErr += Number(tl.errors || 0);
      tBytes += Number(tl.payload_bytes || 0);
      tPgLocal += Number(pg.local_hits || 0);
      tPgWeb += Number(pg.web_queries || 0);
      (j.lanes || []).forEach(function (ln) {
        var key = String(ln.lane || '') + '|' + String(ln.model || '');
        if (!laneMap[key]) {
          laneMap[key] = {
            lane: String(ln.lane || ''), model: String(ln.model || ''), origin: String(ln.origin || ''),
            requested_tier: String(ln.requested_tier || ''), effective_tier: String(ln.effective_tier || ln.tier || ''),
            custody: String(ln.custody || ''), input: 0, cached_read: 0, output: 0, cost_uusd: 0, cost_known: false, wall_ms: 0
          };
        }
        var agg = laneMap[key];
        agg.origin = String(ln.origin || agg.origin);
        agg.requested_tier = String(ln.requested_tier || agg.requested_tier);
        agg.effective_tier = String(ln.effective_tier || ln.tier || agg.effective_tier);
        agg.custody = String(ln.custody || agg.custody);
        agg.input += Number(ln.input || 0);
        agg.cached_read += Number(ln.cached_read || 0);
        agg.output += Number(ln.output || 0);
        if (ln.pricing_known !== false && ln.cost_uusd != null && !Number.isNaN(Number(ln.cost_uusd))) {
          agg.cost_uusd += Number(ln.cost_uusd);
          agg.cost_known = true;
        }
        agg.wall_ms += Number(ln.wall_ms || 0);
      });
      (tl.by_tool || []).forEach(function (bt) {
        var nm = String(bt.name || 'tool');
        if (!toolMap[nm]) toolMap[nm] = { name: nm, calls: 0, errs: 0, bytes: 0 };
        toolMap[nm].calls += Number(bt.calls || 0);
        toolMap[nm].errs += Number(bt.errs || 0);
        toolMap[nm].bytes += Number(bt.bytes || 0);
      });
    });
    var aggLanes = Object.keys(laneMap).map(function (k) { return laneMap[k]; }).sort(compareLaneEconomics);
    document.querySelectorAll('[data-trace-models-body="1"]').forEach(function (body) {
      body.textContent = '';
      if (aggLanes.length === 0) {
        var empty = document.createElement('span');
        empty.className = 'meta wb-empty-note';
        empty.textContent = 'No model economics recorded yet.';
        body.appendChild(empty);
        return;
      }
      aggLanes.forEach(function (ln) {
        var card = document.createElement('div'); card.className = 'trace-model-card';
        var top = document.createElement('div'); top.className = 'trace-model-top';
        var nm = document.createElement('span'); nm.className = 'mono trace-model-name'; nm.textContent = ln.model;
        var role = document.createElement('span'); role.className = 'meta mono'; role.textContent = ln.lane;
        var dg = ln.requested_tier && ln.effective_tier && ln.requested_tier !== ln.effective_tier;
        var badge = document.createElement('span'); badge.className = dg ? 'badge badge-warn mono' : 'badge badge-ok mono';
        badge.textContent = dg ? (ln.requested_tier + ' -> ' + ln.effective_tier) : ln.effective_tier;
        top.appendChild(nm); top.appendChild(role); top.appendChild(badge);
        var econ = document.createElement('div'); econ.className = 'meta mono num trace-model-econ';
        econ.textContent = formatLaneEconText(ln);
        card.appendChild(top); card.appendChild(econ); body.appendChild(card);
      });
    });
    var kv = tIn > 0 ? Math.min(100, Math.floor((tCached * 100) / tIn)) : 0;
    var kvB = SM.kvPctBucket(kv);
    var last = livePerfTurns[livePerfTurns.length - 1];
    var z2 = last.tokens && last.tokens.zone2_ctx_pct != null ? Number(last.tokens.zone2_ctx_pct) : 0;
    var z2B = SM.kvPctBucket(z2);
    var tps = tWall > 0 ? Math.floor((tOut * 1000) / tWall) : 0;
    var oh = ((tReas + Math.floor(tBytes / 4)) / Math.max(1, tVis)).toFixed(1);
    document.querySelectorAll('[data-perf-panel="1"]').forEach(function (panel) {
      var target = panel.querySelector('.perf-root') || panel;
      target.textContent = '';
      var s1 = document.createElement('div'); s1.className = 'perf-sec';
      var h1 = document.createElement('div'); h1.className = 'perf-hdr meta'; h1.textContent = 'Token Economics';
      s1.appendChild(h1);
      s1.appendChild(makePerfRow('Input', tIn + ' (' + tCached + ' cached / ' + (tIn - tCached) + ' new)'));
      s1.appendChild(makePerfRow('KV cache hit', kv + '%'));
      var b1 = document.createElement('div'); b1.className = 'kv-bar';
      var f1 = document.createElement('i'); f1.className = 'kv-bar-fill'; f1.setAttribute('data-pct', String(kvB));
      b1.appendChild(f1); s1.appendChild(b1);
      s1.appendChild(makePerfRow('Output', tOut + ' (' + tReas + ' reas / ' + tVis + ' vis)'));
      s1.appendChild(makePerfRow('Overhead', oh + 'x'));
      s1.appendChild(makePerfRow('Zone-2 ctx', z2 + '%'));
      var b2 = document.createElement('div'); b2.className = 'kv-bar';
      var f2 = document.createElement('i'); f2.className = 'kv-bar-fill'; f2.setAttribute('data-pct', String(z2B));
      b2.appendChild(f2); s1.appendChild(b2);
      s1.appendChild(makePerfRow('Throughput', tps + ' tok/s · ' + (tWall / 1000).toFixed(1) + 's'));
      s1.appendChild(makePerfRow('Cost', formatCostUusd(tCostKnown ? tCost : null)));
      target.appendChild(s1);
      var s2 = document.createElement('div'); s2.className = 'perf-sec';
      var h2 = document.createElement('div'); h2.className = 'perf-hdr meta'; h2.textContent = 'Models & Serving Origin';
      s2.appendChild(h2);
      s2.appendChild(makePerfRow('Profile', String(last.profile || state.modelId || 'local-only') + ' · ' + String(last.reasoning_effort || 'auto')));
      s2.appendChild(makePerfRow('Origin', String(last.provider || '') + ' · ' + String(last.custody || '')));
      aggLanes.forEach(function (ln) {
        var lr = document.createElement('div'); lr.className = 'perf-lane';
        var lm = document.createElement('span'); lm.className = 'mono'; lm.textContent = ln.lane + ' · ' + ln.model;
        var downgraded = ln.requested_tier && ln.effective_tier && ln.requested_tier !== ln.effective_tier;
        var lb = document.createElement('span'); lb.className = downgraded ? 'badge badge-warn mono' : 'badge badge-ok mono';
        lb.textContent = downgraded ? (ln.requested_tier + ' -> ' + ln.effective_tier) : ln.effective_tier;
        lr.appendChild(lm); lr.appendChild(lb); s2.appendChild(lr);
        if (ln.input > 0 || ln.output > 0 || (ln.cost_known !== false && ln.cost_uusd > 0)) {
          var sub = document.createElement('div'); sub.className = 'meta mono num trace-model-econ';
          sub.textContent = formatLaneEconText(ln);
          s2.appendChild(sub);
        }
      });
      target.appendChild(s2);
      var s3 = document.createElement('div'); s3.className = 'perf-sec';
      var h3 = document.createElement('div'); h3.className = 'perf-hdr meta'; h3.textContent = 'Grounding & Tools';
      s3.appendChild(h3);
      if (tPgLocal > 0 || tPgWeb > 0) {
        s3.appendChild(makePerfRow('Pre-ground', tPgLocal + ' local · ' + tPgWeb + ' web'));
      }
      s3.appendChild(makePerfRow('Tool totals', tCalls + ' calls · ' + tErr + ' err · ' + (tBytes / 1024).toFixed(1) + ' KB'));
      Object.keys(toolMap).sort(function (a, b) { return toolMap[b].bytes - toolMap[a].bytes; }).forEach(function (k) {
        var row = toolMap[k];
        s3.appendChild(makePerfRow(row.name, row.calls + 'c · ' + row.errs + 'e · ' + (row.bytes / 1024).toFixed(1) + 'KB'));
      });
      target.appendChild(s3);
    });
  }

  function renderLivePerfTurn(summaryJson) {
    var parsed = null;
    try { parsed = JSON.parse(String(summaryJson || '')); } catch (_) { return; }
    if (!parsed || typeof parsed !== 'object') return;
    if (parsed.turn_id != null) {
      var idx = livePerfTurns.findIndex(function (t) { return t && t.turn_id === parsed.turn_id; });
      if (idx >= 0) {
        livePerfTurns[idx] = parsed;
        renderPerfPanelFromTurns();
        return;
      }
    }
    livePerfTurns.push(parsed);
    renderPerfPanelFromTurns();
  }

  function dispatch(action) {
    state = SM.reduce(state, action);
    syncChrome();
    return state;
  }

  function formatCostUusd(uusd) {
    if (uusd == null || Number.isNaN(Number(uusd))) return '—';
    return '$' + (Number(uusd) / 1000000).toFixed(4);
  }

  function syncTelemetryDom() {
    var tok = state.telemetry.tokens;
    var kv = state.telemetry.kvPct;
    var cost = state.telemetry.costUusd;
    var tokTxt = tok != null ? String(tok) : '—';
    var kvTxt = kv != null ? (String(kv) + '%') : '—';
    var costTxt = formatCostUusd(cost);
    var bucket = SM.kvPctBucket(kv);
    document.querySelectorAll('[data-trace-field="seq"]').forEach(function (el) { el.textContent = String(cursorSeq); });
    document.querySelectorAll('[data-trace-field="turn-state"]').forEach(function (el) { el.textContent = state.turnStatus; });
    document.querySelectorAll('[data-trace-field="tokens"]').forEach(function (el) { el.textContent = tokTxt; });
    document.querySelectorAll('[data-trace-field="kv"]').forEach(function (el) { el.textContent = kvTxt; });
    document.querySelectorAll('[data-trace-field="cost"]').forEach(function (el) { el.textContent = costTxt; });
    document.querySelectorAll('[data-trace-field="kv-bar"]').forEach(function (el) { el.setAttribute('data-pct', String(bucket)); });
    var stageSeq = document.getElementById('wb-stage-seq');
    if (stageSeq) stageSeq.textContent = String(cursorSeq);
    var topEl = document.getElementById('wb-top-telemetry');
    if (topEl) topEl.textContent = tokTxt + ' tok · KV ' + kvTxt + ' · ' + costTxt;
    if (tok != null || kv != null || cost != null) {
      try { sessionStorage.setItem('milieu-tel-' + state.wid, JSON.stringify(state.telemetry)); } catch (_) {}
    }
  }

  function formatMemBytes(n) {
    if (typeof n !== 'number' || !isFinite(n) || n < 0) return '—';
    var gib = 1073741824;
    var mib = 1048576;
    if (n >= gib && n % gib === 0) return String(Math.floor(n / gib)) + ' GiB';
    if (n >= mib) return String(Math.floor(n / mib)) + ' MiB';
    if (n >= 1024) return String(Math.floor(n / 1024)) + ' KiB';
    return String(Math.floor(n)) + ' B';
  }

  function syncLatentMemoryDom(p) {
    if (!p || typeof p !== 'object') return;
    var bps = typeof p.engram_hit_bps === 'number' ? Math.max(0, Math.min(10000, Math.floor(p.engram_hit_bps))) : null;
    var engramTxt = bps != null ? String(Math.floor(bps / 100)) + '.' + String(bps % 100).padStart(2, '0') + '%' : '—';
    var q16 = typeof p.conformal_wealth_q16 === 'number' ? Math.max(0, Math.floor(p.conformal_wealth_q16)) : null;
    var wealthTxt = q16 != null ? (Math.floor((q16 * 100) / 65536) / 100).toFixed(2) + 'x' : '—';
    var alarm = Boolean(p.ville_alarm);
    var map = {
      gdn: formatMemBytes(p.gdn_state_bytes),
      hola: typeof p.hola_active_slots === 'number' ? String(Math.floor(p.hola_active_slots)) : '—',
      hlpt: formatMemBytes(p.hlpt_shared_kv_bytes),
      dedup: typeof p.loop_dedup_pruned_tokens === 'number' ? String(Math.floor(p.loop_dedup_pruned_tokens)) : '—',
      engram: engramTxt,
      wealth: wealthTxt,
      ville: alarm ? 'ALARM' : 'ok'
    };
    Object.keys(map).forEach(function (k) {
      document.querySelectorAll('[data-mem-field="' + k + '"]').forEach(function (el) {
        el.textContent = map[k];
        if (k === 'ville') {
          el.className = alarm ? 'badge badge-warn mono' : 'badge badge-ok mono';
        }
      });
    });
  }

  function syncStageViewDom() {
    if (!streamEl || !diffViewEl) return;
    var showDiff = state.stageView === 'diff' && state.view !== 'home';
    streamEl.hidden = showDiff;
    diffViewEl.hidden = !showDiff;
    if (showDiff) renderDiffStage();
    document.querySelectorAll('[data-stage-view]').forEach(function (b) {
      var on = b.getAttribute('data-stage-view') === (showDiff ? 'diff' : 'stream');
      b.classList.toggle('is-active', on);
      b.setAttribute('aria-selected', on ? 'true' : 'false');
    });
  }

  function renderDiffStage() {
    if (!diffViewEl || !streamEl) return;
    var card = streamEl.querySelector('.warrant-card');
    diffViewEl.textContent = '';
    if (card) {
      diffViewEl.appendChild(card.cloneNode(true));
      return;
    }
    var empty = document.createElement('div');
    empty.className = 'wb-empty';
    var p = document.createElement('p');
    p.className = 'meta';
    p.textContent = 'No parked warrant awaiting diff review.';
    empty.appendChild(p);
    diffViewEl.appendChild(empty);
  }

  function syncSendButtons() {
    if (sendBtn && inputEl) {
      sendBtn.disabled = !inputEl.value.trim() || state.turnOp === 'sending';
    }
    if (homeSendBtn && homeInput) {
      homeSendBtn.disabled = !homeInput.value.trim() || state.sessionOp !== 'idle';
    }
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
    if (inactiveBar) inactiveBar.hidden = !state.inactive;
    if (statusLabel) statusLabel.textContent = state.turnStatus;
    if (mobileTitleEl && state.view !== 'home' && sessionTitlesById[state.wid]) {
      mobileTitleEl.textContent = sessionTitlesById[state.wid];
    }
    if (stopBtn) stopBtn.hidden = !state.showStop;
    if (parkBadge) {
      if (state.parked) {
        parkBadge.className = 'badge badge-warn mono';
        parkBadge.textContent = 'Parked';
      } else if (state.turnStatus === 'active' || state.turnStatus === 'sending') {
        parkBadge.className = 'badge badge-accent mono';
        parkBadge.textContent = state.turnStatus === 'sending' ? 'Sending…' : 'Streaming';
      } else {
        parkBadge.className = 'badge badge-ok mono';
        parkBadge.textContent = 'Ready';
      }
    }
    var diffDot = document.getElementById('wb-diff-dot');
    if (diffDot) diffDot.hidden = !state.parked;
    var stageDot = document.getElementById('wb-stage-diff-dot');
    if (stageDot) stageDot.hidden = !state.parked;
    if (connLed) {
      connLed.className = 'led ' + ((state.connState === 'reconnecting' || state.inactive || state.parked) ? 'led-warn' : 'led-ok');
    }

    var midTurn = SM.isMidTurnStatus(state.turnStatus);
    if (sendBtn) {
      sendBtn.textContent = midTurn ? 'Steer' : 'Send';
      sendBtn.setAttribute('aria-label', midTurn ? 'Steer active turn' : 'Send');
    }
    if (inputEl) {
      inputEl.placeholder = state.turnStatus === 'active'
        ? 'Steer active turn…'
        : (state.turnStatus === 'parked' ? 'Steer parked turn…' : 'Message session, @file, or /cmd…');
    }

    document.querySelectorAll('[data-nav-tab]').forEach(function (b) {
      var tab = b.getAttribute('data-nav-tab');
      b.classList.toggle('is-active', tab === state.mobileTab);
      if (tab === 'diff') b.disabled = state.view === 'home';
    });

    document.querySelectorAll('[data-session-actions-sec]').forEach(function (sec) {
      sec.hidden = state.view === 'home';
    });
    var actionsDisabled = state.view === 'home' || !state.hasTurns || state.turnStatus === 'active' || state.turnStatus === 'sending';
    document.querySelectorAll('[data-compact-zone2]').forEach(function (b) {
      b.disabled = actionsDisabled;
      b.title = actionsDisabled ? 'Available after the first turn while idle' : 'Compact session context';
    });
    document.querySelectorAll('[data-undo-turn]').forEach(function (b) {
      b.disabled = actionsDisabled;
      b.classList.toggle('btn-err', state.undoArmed);
      b.textContent = state.undoArmed ? 'Confirm Undo?' : 'Undo Turn';
      b.title = actionsDisabled ? 'Available after the first turn while idle' : (state.undoArmed ? 'Click again to revert the last turn' : 'Revert the last turn');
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
    syncTelemetryDom();
    syncStageViewDom();
    syncSendButtons();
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

  function renderMdNodes(parent, nodes) {
    nodes.forEach(function (n) {
      if (n.type === 'text') {
        parent.appendChild(document.createTextNode(n.value));
      } else if (n.type === 'code') {
        var code = document.createElement('code');
        code.textContent = n.value;
        parent.appendChild(code);
      } else if (n.type === 'strong') {
        var strong = document.createElement('strong');
        renderMdNodes(strong, n.children || []);
        parent.appendChild(strong);
      } else if (n.type === 'em') {
        var em = document.createElement('em');
        renderMdNodes(em, n.children || []);
        parent.appendChild(em);
      } else if (n.type === 'link') {
        var a = document.createElement('a');
        a.href = n.href;
        a.target = '_blank';
        a.rel = 'noopener noreferrer';
        renderMdNodes(a, n.children || []);
        parent.appendChild(a);
      }
    });
  }

  function appendInlineMd(parent, text) {
    renderMdNodes(parent, SM.parseInlineMd(text));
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
      || Boolean(SM.matchFenceOpen(line))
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
      var fence;
      if (!trimmed) {
        i += 1;
      } else if ((fence = SM.matchFenceOpen(line))) {
        var codeLines = [];
        i += 1;
        while (i < lines.length && !SM.isFenceClose(lines[i], fence)) { codeLines.push(lines[i]); i += 1; }
        i += 1;
        if (fence.lang === 'visual') {
          var vSlot = document.createElement('div');
          vSlot.className = 'visual-slot visual-pending mono meta';
          vSlot.textContent = '◐ Rendering visual…';
          hydrateVisualSlot(vSlot, codeLines.join('\n'));
          frag.appendChild(vSlot);
        } else {
          var pre = document.createElement('pre');
          var codeEl = document.createElement('code');
          codeEl.textContent = codeLines.join('\n');
          pre.appendChild(codeEl);
          frag.appendChild(pre);
        }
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
        var headers = splitTableRow(lines[i]);
        headers.forEach(function (cell) {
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
          splitTableRow(lines[i]).forEach(function (cell, cIdx) {
            var td = document.createElement('td');
            td.setAttribute('data-label', headers[cIdx] || '');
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

  function sanitizeVisualFragment(htmlStr) {
    var parser = new DOMParser();
    var doc = parser.parseFromString(htmlStr, 'text/html');
    doc.body.querySelectorAll('script,iframe,object,embed').forEach(function (el) { el.remove(); });
    doc.body.querySelectorAll('*').forEach(function (el) {
      var attrs = Array.prototype.slice.call(el.attributes);
      attrs.forEach(function (attr) {
        var name = attr.name.toLowerCase();
        if (name.indexOf('on') === 0 || name === 'style') {
          el.removeAttribute(attr.name);
        } else if (name === 'href' || name === 'xlink:href') {
          var val = String(attr.value || '').replace(/[\u0000-\u0020]+/g, '').toLowerCase();
          if (val.indexOf('javascript:') === 0 || val.indexOf('vbscript:') === 0 || val.indexOf('data:') === 0) {
            el.removeAttribute(attr.name);
          }
        }
      });
    });
    var frag = document.createDocumentFragment();
    while (doc.body.firstChild) frag.appendChild(doc.body.firstChild);
    return frag;
  }

  function hasVisualSeed(container, seed) {
    if (!container || !seed || !container.querySelectorAll) return false;
    var cards = container.querySelectorAll('.visual-card[data-vg-seed]');
    for (var i = 0; i < cards.length; i += 1) {
      if (cards[i].getAttribute('data-vg-seed') === seed) return true;
    }
    return false;
  }

  function buildVisualFallback(label, rawJson) {
    var det = document.createElement('details');
    det.className = 'tool-row';
    det.setAttribute('data-role', 'visual-fallback');
    var sum = document.createElement('summary');
    sum.className = 'tool-summary';
    var g = document.createElement('span');
    g.className = 'warn-txt';
    g.textContent = '◐';
    var nm = document.createElement('span');
    nm.className = 'mono tool-name';
    nm.textContent = label;
    var ch = document.createElement('span');
    ch.className = 'meta mono tool-chev';
    ch.setAttribute('aria-hidden', 'true');
    ch.textContent = '▸';
    sum.appendChild(g); sum.appendChild(nm); sum.appendChild(ch);
    var body = document.createElement('div');
    body.className = 'tool-detail mono meta';
    body.textContent = String(rawJson || '').trim();
    det.appendChild(sum); det.appendChild(body);
    return det;
  }

  var inflightVisualSeeds = new Set();
  var renderedVisualKeys = new Set();

  function visualDedupKey(payload) {
    try { return JSON.stringify(payload); } catch (_) { return ''; }
  }

  function hydrateVisualSlot(slot, rawJson) {
    var payload;
    try {
      payload = JSON.parse(rawJson);
    } catch (_) {
      if (slot.parentNode) {
        slot.parentNode.replaceChild(buildVisualFallback('Visual payload (raw JSON)', rawJson), slot);
      }
      return;
    }
    var dedupKey = visualDedupKey(payload);
    if (dedupKey && (inflightVisualSeeds.has(dedupKey) || renderedVisualKeys.has(dedupKey))) {
      if (slot.parentNode) slot.parentNode.removeChild(slot);
      return;
    }
    if (dedupKey) inflightVisualSeeds.add(dedupKey);
    postJson('/api/v1/visual/render', payload).then(function (res) {
      if (dedupKey) inflightVisualSeeds.delete(dedupKey);
      if (!slot.parentNode) return;
      if (res.ok && res.data && res.data.html) {
        var frag = sanitizeVisualFragment(res.data.html);
        var incoming = frag.querySelector ? frag.querySelector('.visual-card[data-vg-seed]') : null;
        var seed = incoming ? incoming.getAttribute('data-vg-seed') : null;
        if (seed && streamEl && hasVisualSeed(streamEl, seed)) {
          slot.parentNode.removeChild(slot);
          return;
        }
        if (dedupKey) renderedVisualKeys.add(dedupKey);
        slot.parentNode.replaceChild(frag, slot);
      } else {
        slot.parentNode.replaceChild(buildVisualFallback('Visual payload (invalid)', rawJson), slot);
      }
    }).catch(function () {
      if (dedupKey) inflightVisualSeeds.delete(dedupKey);
      if (slot.parentNode) {
        slot.parentNode.replaceChild(buildVisualFallback('Visual payload (raw JSON)', rawJson), slot);
      }
    });
  }

  function renderAllMarkdown() {
    document.querySelectorAll('.msg-asst .msg-md-seg').forEach(function (seg) {
      if (seg.getAttribute('data-md-done') === '1') return;
      var raw = seg.textContent || '';
      seg.textContent = '';
      seg.appendChild(formatMarkdown(raw));
      seg.setAttribute('data-md-done', '1');
    });
    document.querySelectorAll('.msg-asst .msg-body').forEach(function (el) {
      if (el.getAttribute('data-md-done') === '1') return;
      if (el.closest && el.closest('[data-streaming="true"]')) return;
      if (el.querySelector('.msg-md-seg, .visual-card, [data-role="visual-fallback"]')) {
        el.setAttribute('data-md-done', '1');
        return;
      }
      var raw = el.textContent || '';
      el.textContent = '';
      el.appendChild(formatMarkdown(raw));
      el.setAttribute('data-md-done', '1');
    });
    if (activeArticle && activeRawText) {
      renderLiveMarkdown(activeArticle, true);
    }
  }

  function findDirectChild(parent, cls) {
    for (var i = 0; i < parent.children.length; i += 1) {
      if (parent.children[i].classList && parent.children[i].classList.contains(cls)) {
        return parent.children[i];
      }
    }
    return null;
  }

  function ensureLiveMdContainers(body) {
    body.setAttribute('data-md-live', '1');
    var committed = findDirectChild(body, 'md-committed');
    var tail = findDirectChild(body, 'md-tail');
    if (!committed || !tail) {
      body.textContent = '';
      committed = document.createElement('div');
      committed.className = 'md-committed';
      tail = document.createElement('div');
      tail.className = 'md-tail';
      body.appendChild(committed);
      body.appendChild(tail);
    }
    return { committed: committed, tail: tail };
  }

  function cancelLiveMdSchedule() {
    if (liveMdRaf != null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(liveMdRaf);
      liveMdRaf = null;
    }
    if (liveMdTimer != null) {
      clearTimeout(liveMdTimer);
      liveMdTimer = null;
    }
  }

  function renderLiveMarkdown(art, resetCommitted) {
    if (!art) return;
    var body = art.querySelector('[data-role="body"]');
    if (!body) return;
    var near = isNearBottom();
    var box = ensureLiveMdContainers(body);
    if (resetCommitted || activeRawText.length < committedCharOffset) {
      box.committed.textContent = '';
      committedCharOffset = 0;
    }
    var parts = SM.splitStreamingMarkdownIncremental(activeRawText, committedCharOffset);
    for (var i = 0; i < parts.committedBlocks.length; i += 1) {
      box.committed.appendChild(formatMarkdown(parts.committedBlocks[i]));
    }
    committedCharOffset = parts.nextOffset;
    box.tail.textContent = '';
    if (parts.tail) {
      if (SM.isVisualFenceOpen && SM.isVisualFenceOpen(parts.tail)) {
        var pending = document.createElement('div');
        pending.className = 'visual-pending mono meta';
        pending.textContent = '◐ Composing visual…';
        box.tail.appendChild(pending);
      } else {
        box.tail.appendChild(formatMarkdown(SM.virtualCloseFence(parts.tail)));
      }
    }
    lastLiveRenderMs = Date.now();
    if (near) scrollToBottom(true);
  }

  function scheduleLiveMarkdown() {
    if (!activeArticle) return;
    if (liveMdRaf != null || liveMdTimer != null) return;
    var runFrame = function () {
      liveMdRaf = null;
      if (activeArticle) renderLiveMarkdown(activeArticle, false);
    };
    var queueRaf = function () {
      if (typeof requestAnimationFrame === 'function') {
        liveMdRaf = requestAnimationFrame(runFrame);
      } else {
        runFrame();
      }
    };
    var elapsed = Date.now() - lastLiveRenderMs;
    if (elapsed >= LIVE_MD_MIN_MS) {
      queueRaf();
    } else {
      liveMdTimer = setTimeout(function () {
        liveMdTimer = null;
        queueRaf();
      }, LIVE_MD_MIN_MS - elapsed);
    }
  }

  function removeEmptyBanner() {
    var empty = streamEl ? streamEl.querySelector('.wb-empty') : null;
    if (empty) empty.remove();
  }

  function restoreEmptyIfNeeded() {
    if (!streamEl) return;
    if (streamEl.querySelector('.msg, .tool-row, .warrant-card')) return;
    if (streamEl.querySelector('.wb-empty')) return;
    var wrap = document.createElement('div');
    wrap.className = 'wb-empty';
    var h1 = document.createElement('h1');
    h1.className = 'wb-empty-title';
    h1.textContent = 'New Session';
    var p = document.createElement('p');
    p.className = 'meta';
    p.textContent = 'Submit a prompt below, or open Commands or Settings.';
    wrap.appendChild(h1);
    wrap.appendChild(p);
    streamEl.appendChild(wrap);
  }

  function appendUserMessage(text) {
    if (!streamEl) return null;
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
    var near = isNearBottom();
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
    deltaLog = [];
    committedCharOffset = 0;
    lastLiveRenderMs = 0;
    cancelLiveMdSchedule();
    if (near) scrollToBottom(true);
    return art;
  }

  function sealStreamingArticle() {
    cancelLiveMdSchedule();
    if (!activeArticle) {
      var found = streamEl ? streamEl.querySelector('.msg-asst[data-streaming="true"]') : null;
      if (!found) return;
      activeArticle = found;
      var bodyExisting = found.querySelector('[data-role="body"]');
      activeRawText = bodyExisting ? (bodyExisting.textContent || '') : '';
    }
    var near = isNearBottom();
    var body = activeArticle.querySelector('[data-role="body"]');
    if (body) {
      body.removeAttribute('data-md-live');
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
    deltaLog = [];
    committedCharOffset = 0;
    lastLiveRenderMs = 0;
    if (near) scrollToBottom(true);
  }

  function findToolCardByCallId(callId) {
    if (!streamEl) return null;
    var cards = streamEl.querySelectorAll('[data-call-id]');
    for (var i = 0; i < cards.length; i += 1) {
      if (cards[i].getAttribute('data-call-id') === callId) return cards[i];
    }
    return null;
  }

  function isToolCardError(p) {
    if (p.exit_code != null && Number(p.exit_code) !== 0) return true;
    var raw = String(p.output_preview || '');
    if (raw.indexOf('"ok":false') !== -1 || raw.indexOf('"ok": false') !== -1) return true;
    try {
      var parsed = JSON.parse(raw);
      if (parsed && parsed.ok === false) return true;
    } catch (_) {}
    return false;
  }

  function renderSessionRuns() {
    document.querySelectorAll('[data-runs-list]').forEach(function (el) {
      el.textContent = '';
      if (!sessionRuns.length) {
        var note = document.createElement('span');
        note.className = 'meta wb-empty-note';
        note.textContent = state.view === 'home' ? 'Open a session to view runs.' : 'No tool runs in this session yet.';
        el.appendChild(note);
        return;
      }
      sessionRuns.forEach(function (r) {
        var btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'run-row';
        btn.setAttribute('data-focus-call', r.callId);
        var g = document.createElement('span');
        g.className = r.running ? 'warn-txt' : (r.isErr ? 'err-txt' : 'ok-txt');
        g.textContent = r.running ? '◐' : (r.isErr ? '✕' : '✓');
        var n = document.createElement('span');
        n.className = 'mono tool-name';
        n.textContent = r.toolName;
        var pr = document.createElement('span');
        pr.className = 'meta mono tool-preview';
        pr.textContent = r.preview;
        btn.appendChild(g); btn.appendChild(n); btn.appendChild(pr);
        el.appendChild(btn);
      });
    });
  }

  function formatVisualEvidenceSummary(raw) {
    try {
      var doc = JSON.parse(String(raw || ''));
      if (doc && typeof doc === 'object' && doc.title && doc.spec && typeof doc.spec === 'object') {
        var sp = doc.spec;
        var count = 0;
        if (Array.isArray(sp.steps)) count = sp.steps.length;
        else if (Array.isArray(sp.nodes)) count = sp.nodes.length;
        else if (Array.isArray(sp.bands)) count = sp.bands.length;
        else if (Array.isArray(sp.events)) count = sp.events.length;
        else if (Array.isArray(sp.rows)) count = sp.rows.length;
        else if (Array.isArray(sp.cells)) count = sp.cells.length;
        return String(doc.title) + ' (' + count + ')';
      }
    } catch (_) {}
    return String(raw || '');
  }

  function buildEvidenceCard(ev) {
    var row = document.createElement('div');
    row.className = 'ev-row';
    var hdr = document.createElement('div');
    hdr.className = 'ev-hdr';
    var title = document.createElement('span');
    title.className = 'mono ev-title';
    title.textContent = ev.title || 'Evidence';
    var badge = document.createElement('span');
    badge.className = 'badge mono ' + (ev.admission === 'checked' ? 'badge-ok' : 'badge-warn');
    badge.textContent = ev.admission || 'checked';
    hdr.appendChild(title); hdr.appendChild(badge);
    var sum = document.createElement('div');
    sum.className = 'meta mono ev-sum';
    var baseSum = String(ev.title || '').indexOf('visual · ') === 0
      ? formatVisualEvidenceSummary(ev.summary)
      : String(ev.summary || '');
    var tail = ev.exitLabel ? (' · ' + ev.exitLabel) : '';
    sum.textContent = baseSum + tail;
    row.appendChild(hdr); row.appendChild(sum);
    return row;
  }

  function renderSessionEvidence() {
    document.querySelectorAll('[data-evidence-list]').forEach(function (el) {
      el.textContent = '';
      if (!sessionEvidence.length) {
        var note = document.createElement('span');
        note.className = 'meta wb-empty-note';
        note.textContent = 'No verified citations in this session yet.';
        el.appendChild(note);
        return;
      }
      sessionEvidence.forEach(function (ev) {
        el.appendChild(buildEvidenceCard(ev));
      });
    });
    var routeCards = sessionEvidence.filter(function (ev) {
      return String(ev.title || '').indexOf('profile ·') === 0;
    });
    document.querySelectorAll('[data-trace-route-list]').forEach(function (el) {
      el.textContent = '';
      routeCards.slice(-4).forEach(function (ev) {
        el.appendChild(buildEvidenceCard(ev));
      });
    });
  }

  function hydrateRunsAndEvidenceFromDom() {
    if (streamEl) {
      streamEl.querySelectorAll('details.tool-row[data-call-id]').forEach(function (card) {
        var cid = card.getAttribute('data-call-id') || '';
        var n = card.querySelector('[data-role="name"]');
        var pr = card.querySelector('[data-role="preview"]');
        var g = card.querySelector('[data-role="glyph"]');
        sessionRuns.push({
          callId: cid,
          toolName: n ? (n.textContent || 'tool') : 'tool',
          preview: pr ? (pr.textContent || '') : '',
          running: g ? g.textContent === '◐' : false,
          isErr: g ? g.textContent === '✕' : false
        });
      });
    }
    var evBox = document.getElementById('wb-evidence-list');
    if (evBox) {
      evBox.querySelectorAll('.ev-row').forEach(function (row) {
        var t = row.querySelector('.ev-title');
        var b = row.querySelector('.badge');
        var s = row.querySelector('.ev-sum');
        sessionEvidence.push({
          title: t ? t.textContent : 'Evidence',
          admission: b ? b.textContent : 'checked',
          summary: s ? s.textContent : '',
          exitLabel: ''
        });
      });
    }
  }

  function upsertToolCard(p) {
    if (!streamEl) return;
    removeEmptyBanner();
    var callId = String(p.call_id || p.tool_name || 'tool');
    var card = findToolCardByCallId(callId);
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
      var chev = document.createElement('span');
      chev.className = 'meta mono tool-chev';
      chev.setAttribute('aria-hidden', 'true');
      chev.textContent = '▸';
      sum.appendChild(glyph); sum.appendChild(name); sum.appendChild(prev); sum.appendChild(chev);
      var det = document.createElement('div');
      det.className = 'tool-detail mono meta';
      det.setAttribute('data-role', 'detail');
      card.appendChild(sum); card.appendChild(det);
      streamEl.appendChild(card);
    }
    var isErr = !p.running && isToolCardError(p);
    var g = card.querySelector('[data-role="glyph"]');
    if (g) {
      if (p.running) { g.className = 'warn-txt'; g.textContent = '◐'; }
      else if (isErr) { g.className = 'err-txt'; g.textContent = '✕'; }
      else { g.className = 'ok-txt'; g.textContent = '✓'; }
    }
    var n = card.querySelector('[data-role="name"]');
    if (n) n.textContent = p.tool_name || 'tool';
    var pr = card.querySelector('[data-role="preview"]');
    if (pr) pr.textContent = p.args_preview || p.output_preview || '';
    var dt = card.querySelector('[data-role="detail"]');
    if (dt) dt.textContent = p.output_preview || p.args_preview || '';

    var runEntry = {
      callId: callId,
      toolName: p.tool_name || 'tool',
      preview: p.args_preview || p.output_preview || '',
      running: Boolean(p.running),
      isErr: isErr
    };
    var existingIdx = sessionRuns.findIndex(function (r) { return r.callId === callId; });
    if (existingIdx >= 0) sessionRuns[existingIdx] = runEntry;
    else sessionRuns.push(runEntry);
    if (!p.running && p.tool_name === 'emit_visual' && !isErr && card.parentNode) {
      try {
        var outer = JSON.parse(String(p.output_preview || ''));
        if (outer && outer.ok === true && typeof outer.visual_json === 'string') {
          var vSlot = document.createElement('div');
          vSlot.className = 'visual-slot visual-pending mono meta';
          vSlot.setAttribute('data-visual-call-id', callId);
          vSlot.textContent = '◐ Rendering visual…';
          card.parentNode.replaceChild(vSlot, card);
          hydrateVisualSlot(vSlot, outer.visual_json);
        }
      } catch (_) {}
    }
    renderSessionRuns();
    scrollToBottom(false);
  }

  function appendThinkingDetails(art) {
    var th = art.querySelector('[data-role="thinking"]');
    if (th) return th;
    th = document.createElement('details');
    th.className = 'tool-row';
    th.setAttribute('data-role', 'thinking');
    var s = document.createElement('summary');
    s.className = 'tool-summary';
    var st = document.createElement('span');
    st.className = 'meta mono';
    st.textContent = 'Thinking…';
    var ch = document.createElement('span');
    ch.className = 'meta mono tool-chev';
    ch.setAttribute('aria-hidden', 'true');
    ch.textContent = '▸';
    s.appendChild(st); s.appendChild(ch);
    var d = document.createElement('div');
    d.className = 'tool-detail mono meta';
    th.appendChild(s); th.appendChild(d);
    art.insertBefore(th, art.querySelector('[data-role="body"]') || null);
    return th;
  }

  function handleSurfaceEvent(msg) {
    if (!msg) return;
    if (msg.seq) cursorSeq = Math.max(cursorSeq, Number(msg.seq));
    var p = (msg && msg.payload) ? msg.payload : msg;
    dispatch({ type: 'SSE_EVENT', event: p });
    var kind = p.type || '';
    if (kind === 'turn_started') {
      activeTurnId = p.turn_id != null ? Number(p.turn_id) : activeTurnId;
      ensureStreamingArticle(p.turn_id);
    } else if (kind === 'reasoning_delta' && p.delta) {
      var artR = ensureStreamingArticle(p.turn_id);
      if (artR) {
        deltaLog.push({ turnId: p.turn_id, seq: Number(msg.seq || 0), kind: 'reasoning', text: String(p.delta) });
        if (deltaLog.length > 4096) deltaLog.shift();
        activeRawReasoning += String(p.delta);
        var th = appendThinkingDetails(artR);
        var det = th.querySelector('.tool-detail');
        if (det) det.textContent = activeRawReasoning;
        scrollToBottom(false);
      }
    } else if (kind === 'text_delta' && p.delta) {
      var artT = ensureStreamingArticle(p.turn_id);
      if (artT) {
        deltaLog.push({ turnId: p.turn_id, seq: Number(msg.seq || 0), kind: 'text', text: String(p.delta) });
        if (deltaLog.length > 4096) deltaLog.shift();
        activeRawText += String(p.delta);
        scheduleLiveMarkdown();
      }
    } else if (kind === 'retract') {
      cancelLiveMdSchedule();
      deltaLog = SM.retractDeltas(deltaLog, p.turn_id != null ? p.turn_id : activeTurnId, p.to_seq);
      activeRawText = deltaLog.filter(function (c) { return c.kind === 'text'; }).map(function (c) { return c.text; }).join('');
      activeRawReasoning = deltaLog.filter(function (c) { return c.kind === 'reasoning'; }).map(function (c) { return c.text; }).join('');
      if (activeArticle) {
        committedCharOffset = 0;
        renderLiveMarkdown(activeArticle, true);
        var rth = activeArticle.querySelector('[data-role="thinking"]');
        if (rth) {
          if (!activeRawReasoning) rth.remove();
          else {
            var rdet = rth.querySelector('.tool-detail');
            if (rdet) rdet.textContent = activeRawReasoning;
          }
        }
      }
    } else if (kind === 'tool_call_card') {
      upsertToolCard(p);
    } else if (kind === 'evidence_published') {
      var exLbl = '';
      if (p.exit && p.exit.code != null) exLbl = 'exit ' + p.exit.code;
      else if (p.exit && p.exit.signal != null) exLbl = 'sig ' + p.exit.signal;
      var evTitle = String(p.title || 'Evidence');
      if (evTitle === 'perf · turn') {
        renderLivePerfTurn(p.summary || '');
        return;
      }
      sessionEvidence.push({
        title: evTitle,
        summary: p.summary || '',
        admission: p.admission || 'checked',
        exitLabel: exLbl
      });
      if (evTitle.indexOf('visual · ') === 0 && streamEl) {
        removeEmptyBanner();
        var liveSlot = document.createElement('div');
        liveSlot.className = 'visual-slot visual-pending mono meta';
        liveSlot.textContent = '◐ Rendering visual…';
        streamEl.appendChild(liveSlot);
        try {
          hydrateVisualSlot(liveSlot, p.summary || '');
        } catch (_) {
          if (liveSlot.parentNode) liveSlot.parentNode.replaceChild(buildVisualFallback(evTitle, p.summary || ''), liveSlot);
        }
        scrollToBottom(false);
      }
      renderSessionEvidence();
      scheduleTracePipeline();
    } else if (kind === 'runtime_telemetry') {
      syncTelemetryDom();
    } else if (kind === 'latent_memory') {
      syncLatentMemoryDom(p);
    } else if (kind === 'turn_done' || kind === 'turn_stopped') {
      sealStreamingArticle();
      foldReadBursts();
      scheduleTracePipeline();
      loadSessions();
    } else if (kind === 'control_applied') {
      if (p.ok === false) {
        lastRejectedSeq = settingAttemptSeq;
        dispatch({
          type: 'SETTING_APPLY_ERR',
          message: p.summary || 'Setting update rejected',
          modelId: lastConfirmedSettings.model,
          reasoning: lastConfirmedSettings.reasoning,
          posture: lastConfirmedSettings.posture
        });
        syncSettingSelects();
        loadModels(true);
        loadSessions(true);
      } else {
        if (p.command && p.command.op === 'switch_model' && p.command.model_id) {
          state.modelId = p.command.model_id;
          lastConfirmedSettings.model = p.command.model_id;
        }
        if (p.command && p.command.op === 'set_posture' && p.command.posture) {
          state.posture = p.command.posture;
          lastConfirmedSettings.posture = p.command.posture;
        }
        var eff = p.reasoning_effort || (p.command && p.command.op === 'set_reasoning' ? p.command.effort : '');
        if (eff) {
          state.reasoning = eff;
          lastConfirmedSettings.reasoning = eff;
        }
        if (p.command && p.command.op === 'undo_turn') {
          if (livePerfTurns.length > 0) {
            livePerfTurns.pop();
            renderPerfPanelFromTurns();
          }
          if (state.view !== 'home') syncSnapshotInPlace();
        }
        syncSettingSelects();
        loadSessions(true);
        loadModels(true);
      }
    } else if (kind === 'turn_parked') {
      renderWarrantCardInPlace(p);
      syncSnapshotInPlace();
    }
  }

  function shortId(raw) {
    var s = String(raw);
    return s.length > 10 ? s.slice(0, 4) + '…' + s.slice(-4) : s;
  }

  function humanizeSessionName(s) {
    var wid = String(s.work_item_id || '1');
    if (s.display_title) return SM.cleanSessionTitle ? SM.cleanSessionTitle(s.display_title) : s.display_title;
    if (sessionTitlesById[wid]) return SM.cleanSessionTitle ? SM.cleanSessionTitle(sessionTitlesById[wid]) : sessionTitlesById[wid];
    var name = String(s.name || '').trim();
    if (!name || name === 'default') return 'Default Session';
    if (/^session-\d{6,}(?:-\d+)*$/.test(name)) {
      return (s._cat === 'empty' ? 'Untitled · #' : 'Session · #') + shortId(wid);
    }
    var spaced = name.replace(/[-_]+/g, ' ').trim();
    if (SM.cleanSessionTitle) return SM.cleanSessionTitle(spaced) || ('Session · #' + shortId(wid));
    return spaced ? (spaced.charAt(0).toUpperCase() + spaced.slice(1)) : ('Session · #' + shortId(wid));
  }

  function buildSessionRowEl(s, activeHighlight, nowMs) {
    var wid = String(s.work_item_id);
    var cat = s._cat || (SM.classifySession ? SM.classifySession(s) : 'chat');
    var title = humanizeSessionName(s);
    var link = document.createElement('a');
    link.href = '/?work_item_id=' + encodeURIComponent(wid);
    link.setAttribute('data-sess-wid', wid);
    link.setAttribute('data-sess-title', title);
    link.setAttribute('data-sess-cat', cat);
    link.setAttribute('data-sess-ts', String(s._ts || 0));
    var isAct = activeHighlight && state.view !== 'home' && wid === state.wid;
    link.className = 'sess-row' + (isAct ? ' is-active' : '');
    var st = s.turn_status || 'idle';
    var ledCls = (st === 'parked' || st === 'interrupted' || st === 'error') ? 'led-warn' : (st === 'active' ? 'led-ok' : 'led-muted');
    var info = document.createElement('span');
    info.className = 'sess-info';
    var top = document.createElement('span');
    top.className = 'sess-top';
    var badge = document.createElement('span');
    badge.className = 'sess-cat mono sess-cat-' + cat;
    badge.textContent = SM.sessionCategoryTag ? SM.sessionCategoryTag(cat) : 'CHAT';
    var nm = document.createElement('span');
    nm.className = 'sess-name';
    nm.textContent = title;
    top.appendChild(badge); top.appendChild(nm);
    var mt = document.createElement('span');
    mt.className = 'sess-meta meta mono num';
    var dateTxt = SM.formatSessionDate ? SM.formatSessionDate(s._ts || s.last_activity_ms || s.created_ms, nowMs) : 'just now';
    var prof = s.profile || (SM.normalizeProfileSlug ? SM.normalizeProfileSlug(s.model_id) : 'local-only');
    var metaParts = [dateTxt];
    if (s.turn_count && Number(s.turn_count) > 0) metaParts.push(String(s.turn_count) + 't');
    metaParts.push(st);
    if (prof && prof !== 'local-only') metaParts.push(prof);
    mt.textContent = metaParts.join(' · ');
    info.appendChild(top); info.appendChild(mt);
    var led = document.createElement('span');
    led.className = 'led ' + ledCls;
    link.appendChild(info); link.appendChild(led);
    return link;
  }

  function renderSessionGroupHdr(label, count, tagName) {
    var hdr = document.createElement(tagName || 'div');
    hdr.className = 'sess-group-hdr meta mono';
    var l = document.createElement('span'); l.textContent = label;
    var c = document.createElement('span'); c.className = 'num'; c.textContent = String(count);
    hdr.appendChild(l); hdr.appendChild(c);
    return hdr;
  }

  function syncSettingSelects() {
    renderModels();
    document.querySelectorAll('[data-setting="reasoning"]').forEach(function (el) { el.value = state.reasoning; });
    document.querySelectorAll('[data-setting="posture"]').forEach(function (el) { el.value = state.posture; });
  }

  function renderSessions(syncActive) {
    var countEl = document.getElementById('wb-sess-count');
    if (countEl) countEl.textContent = String(lastSessions.length);
    if (state.view !== 'home') {
      var cur = lastSessions.find(function (s) { return String(s.work_item_id) === state.wid; });
      if (cur && cur.model_id && (syncActive || !state.modelId)) {
        state.modelId = cur.model_id;
        lastConfirmedSettings.model = cur.model_id;
        renderModels();
      }
    }
    var nowMs = Date.now();
    [
      { id: 'wb-sessions-list', empty: 'No sessions yet.', active: true, filter: true },
      { id: 'wb-mobile-sessions', empty: 'No sessions yet.', active: true, filter: true },
      { id: 'wb-home-sessions', empty: 'No sessions yet.', active: false, filter: false }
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
      var grouped = SM.groupSessionsForRail
        ? SM.groupSessionsForRail(lastSessions, nowMs, t.active && state.view !== 'home' ? state.wid : '', t.filter ? sessFilterQuery : '', t.filter ? sessFilterCat : 'all')
        : { groups: [{ key: 'all', label: 'Sessions', items: lastSessions }], emptyItems: [] };
      if (!grouped.groups.length && !grouped.emptyItems.length) {
        var none = document.createElement('span');
        none.className = 'meta wb-empty-note';
        none.textContent = 'No matching sessions.';
        el.appendChild(none);
        return;
      }
      grouped.groups.forEach(function (grp) {
        el.appendChild(renderSessionGroupHdr(grp.label, grp.items.length, 'div'));
        grp.items.forEach(function (s) { el.appendChild(buildSessionRowEl(s, t.active, nowMs)); });
      });
      if (grouped.emptyItems.length) {
        var det = document.createElement('details');
        det.className = 'sess-empty-fold';
        det.appendChild(renderSessionGroupHdr('Empty', grouped.emptyItems.length, 'summary'));
        grouped.emptyItems.forEach(function (s) { det.appendChild(buildSessionRowEl(s, t.active, nowMs)); });
        el.appendChild(det);
      }
    });
  }

  function loadSessions(syncActive) {
    return fetch('/api/v1/sessions')
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        if (data) {
          lastSessions = Array.isArray(data.sessions) ? data.sessions : ((data.result && Array.isArray(data.result.sessions)) ? data.result.sessions : []);
          renderSessions(Boolean(syncActive));
        }
        return lastSessions;
      })
      .catch(function () { return lastSessions; });
  }

  function renderModels() {
    var selectedModel = state.modelId || 'local-only';
    var activeSlug = SM.normalizeProfileSlug ? SM.normalizeProfileSlug(selectedModel) : selectedModel;
    document.querySelectorAll('[data-trace-field="profile"], [data-active-profile]').forEach(function (el) {
      el.textContent = activeSlug;
    });
    document.querySelectorAll('[data-setting="model"]').forEach(function (sel) {
      sel.textContent = '';
      if (!lastModels.length) {
        var opt0 = document.createElement('option');
        opt0.value = activeSlug;
        opt0.textContent = SM.formatModelLabel(activeSlug);
        sel.appendChild(opt0);
        sel.value = opt0.value;
        return;
      }
      var matchedVal = null;
      lastModels.forEach(function (m) {
        var opt = document.createElement('option');
        opt.value = m.model_id;
        opt.textContent = SM.formatModelLabel(m);
        if (m.model_id === selectedModel || m.model_id === activeSlug) {
          opt.selected = true;
          matchedVal = m.model_id;
        }
        sel.appendChild(opt);
      });
      sel.value = matchedVal != null ? matchedVal : lastModels[0].model_id;
    });
    document.querySelectorAll('[data-model-note]').forEach(function (el) {
      el.classList.remove('warn-txt', 'err-txt');
      if (modelsLoadFailed) {
        el.textContent = 'Profile catalog unavailable — check daemon connection.';
        el.classList.add('warn-txt');
        el.hidden = false;
      } else if (modelsLoaded && lastModels.length === 0) {
        el.textContent = 'No healthy profiles reported by daemon.';
        el.classList.add('warn-txt');
        el.hidden = false;
      } else if (modelsLoaded && lastModels.length === 1) {
        el.textContent = 'Single profile active on current provider.';
        el.hidden = false;
      } else {
        el.textContent = '';
        el.hidden = true;
      }
    });
  }

  function loadModels(syncActive) {
    return fetch('/api/v1/models')
      .then(function (r) { return r.ok ? r.json() : null; })
      .then(function (data) {
        modelsLoaded = true;
        if (data && Array.isArray(data.models)) {
          modelsLoadFailed = false;
          lastModels = data.models;
          if (data.active_model_id && (syncActive || !state.modelId || state.view === 'home')) {
            state.modelId = data.active_model_id;
            lastConfirmedSettings.model = data.active_model_id;
          }
          renderModels();
        } else {
          modelsLoadFailed = true;
          renderModels();
        }
      })
      .catch(function () {
        modelsLoaded = true;
        modelsLoadFailed = true;
        renderModels();
      });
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
    var prevModel = state.modelId;
    var prevReasoning = state.reasoning;
    var prevPosture = state.posture;
    dispatch({ type: 'SETTING_APPLY_START', setting: setting, value: value });
    if (setting === 'posture' && value === 'no-bars' && !state.confirmedNobars) {
      syncSettingSelects();
      return;
    }
    var cmd;
    if (setting === 'model') cmd = { op: 'switch_model', model_id: value };
    else if (setting === 'reasoning') cmd = { op: 'set_reasoning', effort: value };
    else if (setting === 'posture') cmd = { op: 'set_posture', posture: value, confirmed_nobars: value === 'no-bars' && state.confirmedNobars };
    else return;

    var myAttempt = ++settingAttemptSeq;
    document.querySelectorAll('[data-setting="' + setting + '"]').forEach(function (el) { el.value = value; });
    var targetWid = state.view === 'home' ? activeSessionWid() : state.wid;
    submitOp({ type: 'control', command: cmd }, targetWid).then(function (res) {
      if (!res.ok) {
        dispatch({
          type: 'SETTING_APPLY_ERR',
          message: errDetail(res, 'Failed to update ' + setting),
          modelId: prevModel,
          reasoning: prevReasoning,
          posture: prevPosture
        });
        syncSettingSelects();
      } else if (lastRejectedSeq < myAttempt) {
        var settingLabel = setting === 'model' ? 'profile' : setting;
        var displayVal = setting === 'model' ? SM.formatModelLabel(value) : value;
        dispatch({ type: 'SETTING_APPLY_OK', setting: setting, value: value, notice: 'Saved ' + settingLabel + ': ' + displayVal });
      }
    });
  }

  function buildWarrantCardEl(parked) {
    var turnId = parked && parked.turn_id != null ? String(parked.turn_id) : '1';
    var seq = parked && parked.seq != null ? String(parked.seq) : String(cursorSeq || 0);
    var reasonRaw = (parked && parked.reason_summary) || (parked && parked.confirm_prompt) || '';
    var reason = String(reasonRaw).trim() || 'Approval required';
    var ap = (parked && parked.approval && typeof parked.approval === 'object') ? parked.approval : {};
    var tool = String(ap.tool_name || '').trim() || 'tool';
    var digest = String(ap.digest || '');
    var scope = String(ap.scope || '');

    var card = document.createElement('section');
    card.className = 'warrant-card';
    card.setAttribute('data-park-turn', turnId);
    card.setAttribute('data-park-seq', seq);
    card.setAttribute('data-tool-name', tool);

    var hdr = document.createElement('div');
    hdr.className = 'warrant-hdr';
    var badge = document.createElement('span');
    badge.className = 'warn-txt mono';
    badge.textContent = '◐ Warrant parked';
    var seqEl = document.createElement('span');
    seqEl.className = 'meta mono num';
    seqEl.textContent = 'seq ' + seq;
    hdr.appendChild(badge);
    hdr.appendChild(seqEl);
    card.appendChild(hdr);

    var body = document.createElement('div');
    body.className = 'msg-body';
    body.textContent = reason;
    card.appendChild(body);

    if (ap.command_preview && String(ap.command_preview).trim()) {
      var cmd = document.createElement('pre');
      cmd.className = 'mono meta warrant-cmd';
      cmd.textContent = String(ap.command_preview);
      card.appendChild(cmd);
    }

    var actions = document.createElement('div');
    actions.className = 'warrant-actions';

    var bOnce = document.createElement('button');
    bOnce.type = 'button';
    bOnce.className = 'btn btn-ok';
    bOnce.setAttribute('data-approve', turnId);
    bOnce.setAttribute('data-seq', seq);
    bOnce.setAttribute('data-digest', digest);
    bOnce.textContent = 'Allow Once';

    var bSess = document.createElement('button');
    bSess.type = 'button';
    bSess.className = 'btn';
    bSess.setAttribute('data-approve-session', turnId);
    bSess.setAttribute('data-seq', seq);
    bSess.setAttribute('data-scope', scope);
    bSess.setAttribute('data-digest', digest);
    if (!scope) {
      bSess.disabled = true;
      bSess.setAttribute('aria-disabled', 'true');
    }
    bSess.textContent = 'Allow Session';

    var bDeny = document.createElement('button');
    bDeny.type = 'button';
    bDeny.className = 'btn btn-err';
    bDeny.setAttribute('data-reject', turnId);
    bDeny.setAttribute('data-seq', seq);
    bDeny.textContent = 'Deny';

    actions.appendChild(bOnce);
    actions.appendChild(bSess);
    actions.appendChild(bDeny);
    card.appendChild(actions);
    return card;
  }

  function renderWarrantCardInPlace(parked) {
    if (!streamEl) return;
    if (!parked) {
      streamEl.querySelectorAll('.warrant-card').forEach(function (c) { c.remove(); });
      return;
    }
    var near = isNearBottom();
    var pTurn = parked.turn_id != null ? String(parked.turn_id) : '1';
    var pSeq = parked.seq != null ? String(parked.seq) : '';
    var existing = null;
    streamEl.querySelectorAll('.warrant-card').forEach(function (c) {
      if (c.getAttribute('data-park-turn') === pTurn && (!pSeq || c.getAttribute('data-park-seq') === pSeq)) {
        existing = c;
      } else {
        c.remove();
      }
    });
    if (!existing) {
      removeEmptyBanner();
      streamEl.appendChild(buildWarrantCardEl(parked));
      if (near) scrollToBottom(true);
    }
  }

  function syncSnapshotInPlace() {
    if (state.view === 'home' || typeof fetch !== 'function') return;
    if (snapshotSyncInFlight) {
      snapshotSyncPending = true;
      return;
    }
    snapshotSyncInFlight = true;
    var url = '/api/v1/snapshot?work_item_id=' + encodeURIComponent(state.wid);
    fetch(url).then(function (r) {
      if (!r || !r.ok) return null;
      return r.json().catch(function () { return null; });
    }).then(function (data) {
      if (!data) return;
      var snap = (data && data.result && typeof data.result === 'object') ? data.result : data;
      var incomingEpoch = snap.stream_epoch != null ? String(snap.stream_epoch) : '';
      var seqVal = snap.snapshot_seq != null ? Number(snap.snapshot_seq) : (snap.head_seq != null ? Number(snap.head_seq) : null);
      if (incomingEpoch && streamEpoch && incomingEpoch !== streamEpoch) {
        streamEpoch = incomingEpoch;
        if (seqVal != null) cursorSeq = seqVal;
      } else {
        if (incomingEpoch && !streamEpoch) streamEpoch = incomingEpoch;
        if (seqVal != null) cursorSeq = Math.max(cursorSeq, seqVal);
      }
      var nextTid = (snap.in_flight && snap.in_flight.turn_id != null)
        ? Number(snap.in_flight.turn_id)
        : ((snap.parked && snap.parked.turn_id != null) ? Number(snap.parked.turn_id) : null);
      state.activeTurnId = nextTid;
      if (snap.turn_status) {
        var st = String(snap.turn_status);
        state.turnStatus = st;
        state.showStop = st === 'active';
        state.parked = st === 'parked';
        if (st !== 'active' && st !== 'parked') state.activeTurnId = null;
      }
      if (snap.telemetry && typeof snap.telemetry === 'object') {
        if (snap.telemetry.total_tokens != null) state.telemetry.tokens = Number(snap.telemetry.total_tokens);
        if (snap.telemetry.kv_total_pct != null) state.telemetry.kvPct = Number(snap.telemetry.kv_total_pct);
        state.telemetry.costUusd = snap.telemetry.turn_cost_uusd != null ? Number(snap.telemetry.turn_cost_uusd) : null;
      }
      if (Array.isArray(snap.visible_records)) {
        state.hasTurns = snap.visible_records.length > 0;
      }
      renderWarrantCardInPlace(snap.parked || null);
      syncChrome();
      loadSessions(true);
      scheduleTracePipeline();
    }).catch(function () {
      // Transient snapshot poll errors preserve draft input and open dialogs.
    }).finally(function () {
      snapshotSyncInFlight = false;
      if (snapshotSyncPending) {
        snapshotSyncPending = false;
        syncSnapshotInPlace();
      }
    });
  }

  function focusTopModal(modalId) {
    if (modalId === '#dlg-palette' && paletteIn) {
      paletteIn.focus();
      return;
    }
    var cleanId = modalId ? modalId.replace(/^#/, '') : '';
    var el = cleanId ? document.getElementById(cleanId) : null;
    if (!el) return;
    var active = document.activeElement;
    if (active && active !== document.body && el.contains && el.contains(active)) return;
    var candidates = el.querySelectorAll
      ? el.querySelectorAll('input, button, select, textarea, a[href], summary, [tabindex]')
      : [];
    for (var i = 0; i < candidates.length; i += 1) {
      var cand = candidates[i];
      if (!cand.disabled && cand.focus) {
        cand.focus();
        return;
      }
    }
    if (el.focus) el.focus();
  }

  function openSingleDialog(id) {
    var key = '#' + id;
    var allowStack = id === 'dlg-palette';
    if (!allowStack) {
      document.querySelectorAll('dialog[open]').forEach(function (d) {
        if (d.id !== id) {
          var sibKey = '#' + d.id;
          modalStack = modalStack.filter(function (k) { return k !== sibKey; });
          delete modalReturnFocus[sibKey];
          if (d.close) d.close();
        }
      });
    }
    var dlg = document.getElementById(id);
    if (!dlg || !dlg.showModal) return;
    if (modalStack[modalStack.length - 1] !== key) {
      modalReturnFocus[key] = document.activeElement || null;
    }
    modalStack = SM.pushModal(modalStack, key);
    if (id === 'dlg-palette') {
      if (paletteIn) paletteIn.value = '';
      paletteIdx = 0;
      collectObservedFiles();
      renderPalette();
    }
    if (id === 'dlg-inspector') {
      syncTelemetryDom();
      renderSessionEvidence();
      renderSessionRuns();
    }
    if (id === 'dlg-sessions') loadSessions();
    if (id === 'dlg-settings') loadModels();
    if (!dlg.open) dlg.showModal();
    if (id === 'dlg-palette' && paletteIn) paletteIn.focus();
  }

  function collectObservedFiles() {
    document.querySelectorAll('[data-steer-anchor]').forEach(function (el) {
      var clean = (el.getAttribute('data-steer-anchor') || '').split(':L')[0];
      if (clean.startsWith('@')) observedFiles.add(clean);
    });
  }

  function executePaletteItem(item) {
    var d = document.getElementById('dlg-palette');
    if (d && d.close) d.close();
    if (item && item.run) item.run();
  }

  function executeUndoTurn() {
    if (state.view === 'home' || !state.hasTurns || state.turnStatus === 'active' || state.turnStatus === 'sending') return;
    if (undoTimer) { clearTimeout(undoTimer); undoTimer = null; }
    dispatch({ type: 'SETTING_APPLY_START', setting: 'undo', value: '1' });
    submitOp({ type: 'control', command: { op: 'undo_turn' } }, state.wid).then(function (r) {
      if (r.ok) syncSnapshotInPlace();
      else dispatch({ type: 'SETTING_APPLY_ERR', message: errDetail(r, 'Undo failed') });
    });
  }

  function renderPalette() {
    if (!paletteList) return;
    var q = paletteIn ? paletteIn.value.trim().toLowerCase() : '';
    var items = [
      { label: '/new', hint: 'session', run: createNewSession },
      { label: '/home', hint: 'view', run: function () { window.location.href = '/'; } },
      { label: '/settings', hint: 'dialog', run: function () { openSingleDialog('dlg-settings'); } },
      { label: '/trace', hint: 'inspector', run: function () { openSingleDialog('dlg-inspector'); } },
      { label: '/perf-toggle', hint: 'settings', run: function () {
        perfPanelVisible = !perfPanelVisible;
        try { localStorage.setItem('milieu.perf_panel', perfPanelVisible ? 'show' : 'hide'); } catch (_) {}
        applyPerfPanelPref();
      } },
      { label: '/theme', hint: 'toggle', run: function () { dispatch({ type: 'SET_THEME', theme: state.theme === 'dark' ? 'warm-light' : 'dark' }); } }
    ];
    if (perfPanelVisible) {
      items.push({ label: '/perf', hint: 'telemetry', run: function () {
        var deskTab = document.querySelector('[data-itab="perf"]');
        if (deskTab && window.innerWidth >= 1024) { deskTab.click(); return; }
        openSingleDialog('dlg-inspector');
        var sheetTab = document.querySelector('[data-sheet-itab="perf"]');
        if (sheetTab) sheetTab.click();
      } });
    }
    if (state.view !== 'home') {
      items.push({ label: '/stream', hint: 'stage', run: function () { dispatch({ type: 'STAGE_VIEW_SELECT', view: 'stream' }); } });
      items.push({ label: '/diff', hint: 'stage', run: function () { dispatch({ type: 'STAGE_VIEW_SELECT', view: 'diff' }); } });
      items.push({ label: '/undo', hint: 'revert turn', run: executeUndoTurn });
    }
    observedFiles.forEach(function (f) {
      items.push({
        label: f,
        hint: 'file',
        run: function () {
          if (inputEl) {
            inputEl.value = (inputEl.value ? inputEl.value + ' ' : '') + f + ' ';
            syncSendButtons();
            inputEl.focus();
          }
        }
      });
    });
    paletteFiltered = items.filter(function (it) { return !q || it.label.toLowerCase().includes(q) || it.hint.toLowerCase().includes(q); });
    if (paletteIdx >= paletteFiltered.length) paletteIdx = 0;
    if (paletteIdx < 0) paletteIdx = Math.max(0, paletteFiltered.length - 1);
    paletteList.textContent = '';
    if (!paletteFiltered.length) {
      var empty = document.createElement('span');
      empty.className = 'meta wb-empty-note';
      empty.textContent = 'No matching commands or files.';
      paletteList.appendChild(empty);
      return;
    }
    paletteFiltered.forEach(function (it, idx) {
      var b = document.createElement('button');
      b.type = 'button';
      b.className = 'palette-item' + (idx === paletteIdx ? ' is-selected' : '');
      var l = document.createElement('span'); l.className = 'mono'; l.textContent = it.label;
      var h = document.createElement('span'); h.className = 'meta mono'; h.textContent = it.hint;
      b.appendChild(l); b.appendChild(h);
      b.addEventListener('click', function () { executePaletteItem(it); });
      paletteList.appendChild(b);
    });
  }

  function resolveWarrantAction(btn, kindObj, errLabel) {
    var card = btn.closest('.warrant-card');
    if (card && card.getAttribute('data-resolving') === '1') return;
    var pTurn = card ? card.getAttribute('data-park-turn') : '';
    var pSeq = card ? card.getAttribute('data-park-seq') : '';
    var matchingCards = [];
    document.querySelectorAll('.warrant-card').forEach(function (c) {
      if (!pTurn || (c.getAttribute('data-park-turn') === pTurn && c.getAttribute('data-park-seq') === pSeq)) {
        matchingCards.push(c);
      }
    });
    var origLabel = btn.textContent;
    matchingCards.forEach(function (c) {
      c.setAttribute('data-resolving', '1');
      c.querySelectorAll('.warrant-actions button').forEach(function (ab) { ab.disabled = true; });
    });
    btn.textContent = 'Submitting…';
    submitOp(kindObj, state.wid).then(function (r) {
      if (r.ok) {
        matchingCards.forEach(function (c) { c.remove(); });
        syncSnapshotInPlace();
        return;
      }
      matchingCards.forEach(function (c) {
        c.removeAttribute('data-resolving');
        c.querySelectorAll('.warrant-actions button').forEach(function (ab) {
          var noScope = ab.hasAttribute('data-approve-session') && !ab.getAttribute('data-scope');
          ab.disabled = noScope;
        });
      });
      btn.textContent = origLabel;
      dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(r, errLabel) });
    });
  }

  document.addEventListener('input', function (e) {
    var t = e.target;
    if (!t || !t.hasAttribute || !t.hasAttribute('data-sess-filter')) return;
    sessFilterQuery = String(t.value || '');
    document.querySelectorAll('[data-sess-filter]').forEach(function (inp) {
      if (inp !== t) inp.value = sessFilterQuery;
    });
    renderSessions(false);
  });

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
    var t = e.target.closest('button, [data-steer-anchor], [data-vg-detail]');
    if (!t) return;
    if (handleVisualClick(t)) return;
    if (t.hasAttribute('data-sess-cat')) {
      sessFilterCat = t.getAttribute('data-sess-cat') || 'all';
      document.querySelectorAll('[data-sess-cat]').forEach(function (b) {
        b.classList.toggle('is-active', (b.getAttribute('data-sess-cat') || 'all') === sessFilterCat);
      });
      renderSessions(false);
    } else if (t.hasAttribute('data-theme-toggle')) {
      dispatch({ type: 'SET_THEME', theme: state.theme === 'dark' ? 'warm-light' : 'dark' });
    } else if (t.hasAttribute('data-theme-set')) {
      dispatch({ type: 'SET_THEME', theme: t.getAttribute('data-theme-set') });
    } else if (t.hasAttribute('data-perf-panel-set')) {
      perfPanelVisible = t.getAttribute('data-perf-panel-set') === 'show';
      try { localStorage.setItem('milieu.perf_panel', perfPanelVisible ? 'show' : 'hide'); } catch (_) {}
      applyPerfPanelPref();
    } else if (t.hasAttribute('data-trace-models-toggle')) {
      traceModelsVisible = !traceModelsVisible;
      try { localStorage.setItem('milieu.trace_models', traceModelsVisible ? 'show' : 'hide'); } catch (_) {}
      applyTraceModelsPref();
    } else if (t.hasAttribute('data-sheet-itab')) {
      var stab = t.getAttribute('data-sheet-itab');
      document.querySelectorAll('[data-sheet-itab]').forEach(function (b) {
        var on = b.getAttribute('data-sheet-itab') === stab;
        b.classList.toggle('is-active', on);
        b.setAttribute('aria-selected', on ? 'true' : 'false');
      });
      document.querySelectorAll('[data-sheet-ipanel]').forEach(function (p) {
        p.hidden = p.getAttribute('data-sheet-ipanel') !== stab;
      });
    } else if (t.hasAttribute('data-new-session')) {
      createNewSession();
    } else if (t.hasAttribute('data-clear-error')) {
      dispatch({ type: 'CLEAR_ERROR' });
    } else if (t.hasAttribute('data-focus-session')) {
      t.disabled = true;
      postJson('/api/v1/sessions/switch', { work_item_id: state.wid }).then(function (sw) {
        if (sw.ok) {
          dispatch({ type: 'SESSION_FOCUSED' });
          connectSse();
          syncSnapshotInPlace();
        } else {
          t.disabled = false;
          dispatch({ type: 'SESSION_SWITCH_ERR', message: errDetail(sw, 'Focus failed') });
        }
      });
    } else if (t.hasAttribute('data-compact-zone2')) {
      if (t.disabled || state.view === 'home' || !state.hasTurns) return;
      var pct = Number(t.getAttribute('data-compact-zone2') || '50');
      dispatch({ type: 'SETTING_APPLY_START', setting: 'compact', value: String(pct) });
      submitOp({ type: 'control', command: { op: 'compact_zone2', target_pct: pct } }, state.wid).then(function (r) {
        if (r.ok) dispatch({ type: 'SETTING_APPLY_OK', notice: 'Compacted context' });
        else dispatch({ type: 'SETTING_APPLY_ERR', message: errDetail(r, 'Compact failed') });
      });
    } else if (t.hasAttribute('data-undo-turn')) {
      if (t.disabled || state.view === 'home' || !state.hasTurns) return;
      if (!state.undoArmed) {
        dispatch({ type: 'UNDO_ARM' });
        if (undoTimer) clearTimeout(undoTimer);
        undoTimer = setTimeout(function () { dispatch({ type: 'UNDO_CANCEL' }); }, 5000);
        return;
      }
      if (undoTimer) { clearTimeout(undoTimer); undoTimer = null; }
      dispatch({ type: 'SETTING_APPLY_START', setting: 'undo', value: '1' });
      submitOp({ type: 'control', command: { op: 'undo_turn' } }, state.wid).then(function (r) {
        if (r.ok) syncSnapshotInPlace();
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
    } else if (t.hasAttribute('data-stage-view')) {
      dispatch({ type: 'STAGE_VIEW_SELECT', view: t.getAttribute('data-stage-view') });
    } else if (t.hasAttribute('data-mtab')) {
      var mode = t.getAttribute('data-mtab');
      if (state.view === 'home' && mode === 'stream') {
        if (lastSessions.length) window.location.href = '/?work_item_id=' + encodeURIComponent(activeSessionWid());
        else openSingleDialog('dlg-sessions');
        return;
      }
      if (state.view === 'home' && mode === 'diff') return;
      dispatch({ type: 'MOBILE_TAB_SELECT', tab: mode });
    } else if (t.hasAttribute('data-focus-call')) {
      var cid = t.getAttribute('data-focus-call') || '';
      var dlgOpen = document.getElementById('dlg-inspector');
      if (dlgOpen && dlgOpen.open) dlgOpen.close();
      dispatch({ type: 'STAGE_VIEW_SELECT', view: 'stream' });
      var targetCard = findToolCardByCallId(cid);
      if (targetCard) {
        targetCard.open = true;
        targetCard.scrollIntoView({ behavior: 'smooth', block: 'center' });
      }
    } else if (t.hasAttribute('data-open-dialog')) {
      openSingleDialog(t.getAttribute('data-open-dialog'));
    } else if (t.hasAttribute('data-close-dialog')) {
      var clId = t.getAttribute('data-close-dialog');
      var cdlg = document.getElementById(clId);
      if (cdlg && cdlg.close) cdlg.close();
    } else if (t.hasAttribute('data-clear-anchor')) {
      activeAnchor = '';
      if (anchorBar) anchorBar.hidden = true;
    } else if (t.hasAttribute('data-steer-anchor')) {
      activeAnchor = t.getAttribute('data-steer-anchor') || '';
      if (anchorTxt && anchorBar) { anchorTxt.textContent = activeAnchor; anchorBar.hidden = false; }
      if (inputEl) inputEl.focus();
    } else if (t.hasAttribute('data-approve')) {
      resolveWarrantAction(t, {
        type: 'resolve_park',
        turn_id: Number(t.getAttribute('data-approve')),
        expected_seq: Number(t.getAttribute('data-seq')),
        approved: true,
        approved_digest: t.getAttribute('data-digest') || '',
        scope: 'once'
      }, 'Approve failed');
    } else if (t.hasAttribute('data-approve-session')) {
      var sc = t.getAttribute('data-scope');
      if (!sc) return;
      resolveWarrantAction(t, {
        type: 'resolve_park',
        turn_id: Number(t.getAttribute('data-approve-session')),
        expected_seq: Number(t.getAttribute('data-seq')),
        approved: true,
        approved_digest: t.getAttribute('data-digest') || '',
        scope: sc
      }, 'Approve failed');
    } else if (t.hasAttribute('data-reject')) {
      resolveWarrantAction(t, {
        type: 'resolve_park',
        turn_id: Number(t.getAttribute('data-reject')),
        expected_seq: Number(t.getAttribute('data-seq')),
        approved: false
      }, 'Deny failed');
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

  if (paletteIn) {
    paletteIn.addEventListener('input', function () { paletteIdx = 0; renderPalette(); });
    paletteIn.addEventListener('keydown', function (e) {
      if (!paletteFiltered.length) return;
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        paletteIdx = (paletteIdx + 1) % paletteFiltered.length;
        renderPalette();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        paletteIdx = (paletteIdx - 1 + paletteFiltered.length) % paletteFiltered.length;
        renderPalette();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        executePaletteItem(paletteFiltered[paletteIdx] || paletteFiltered[0]);
      }
    });
  }

  if (stopBtn) stopBtn.addEventListener('click', function () {
    var tid = state.activeTurnId != null ? state.activeTurnId : Number(activeTurnId || 0);
    submitOp({ type: 'abort_turn', turn_id: Number(tid || 0) }, state.wid).then(function (r) {
      if (!r.ok) dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(r, 'Stop failed') });
    });
  });

  if (homeForm && homeInput) {
    homeInput.addEventListener('input', syncSendButtons);
    homeInput.addEventListener('keydown', function (e) {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        if (homeForm.requestSubmit) homeForm.requestSubmit();
        else homeForm.dispatchEvent(new Event('submit', { cancelable: true }));
      }
    });
    homeForm.addEventListener('submit', function (e) {
      e.preventDefault();
      var txt = homeInput.value.trim();
      if (!txt || state.sessionOp !== 'idle') return;
      dispatch({ type: 'SESSION_CREATE_START' });
      postJson('/api/v1/sessions/new', { prompt: txt }).then(function (res) {
        if (!res.ok || !res.data || !res.data.work_item_id) {
          dispatch({ type: 'SESSION_CREATE_ERR', message: errDetail(res, 'Failed to create session') });
          return;
        }
        var newWid = String(res.data.work_item_id);
        submitOp({ type: 'new_turn', text: txt }, newWid).then(function () {
          dispatch({ type: 'SESSION_CREATE_OK', wid: newWid });
          window.location.href = '/?work_item_id=' + encodeURIComponent(newWid);
        });
      });
    });
  }

  if (composerForm && inputEl) {
    inputEl.addEventListener('input', syncSendButtons);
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
      if (txt === '/undo') {
        inputEl.value = '';
        activeAnchor = '';
        if (anchorBar) anchorBar.hidden = true;
        syncSendButtons();
        executeUndoTurn();
        return;
      }
      if (activeAnchor) txt = activeAnchor + ' ' + txt;
      inputEl.value = ''; activeAnchor = '';
      if (anchorBar) anchorBar.hidden = true;
      var laneSent = SM.defaultSubmitLane ? SM.defaultSubmitLane(state.turnStatus) : (SM.isMidTurnStatus(state.turnStatus) ? 'steer' : 'immediate');
      var optMsg = appendUserMessage(txt);
      dispatch({ type: 'TURN_SUBMIT_START' });
      function sendWithLane(lane) {
        return submitOp(lane === 'steer' ? { type: 'steer', text: txt } : { type: 'new_turn', text: txt }, state.wid);
      }
      function finishSubmit(res, finalLane) {
        if (!res.ok) {
          if (optMsg && optMsg.parentNode) optMsg.parentNode.removeChild(optMsg);
          restoreEmptyIfNeeded();
          inputEl.value = txt;
          dispatch({ type: 'TURN_SUBMIT_ERR', message: errDetail(res, 'Send failed') });
          return;
        }
        if (!sessionTitlesById[state.wid] || /^Session · /.test(sessionTitlesById[state.wid])) {
          sessionTitlesById[state.wid] = txt.split('\n')[0].trim().slice(0, 52);
        }
        dispatch({ type: 'TURN_SUBMIT_OK', lane: finalLane });
        loadSessions();
      }
      sendWithLane(laneSent).then(function (res) {
        if (!res.ok) {
          var low = errDetail(res, 'Send failed').toLowerCase();
          if (laneSent === 'immediate' && (low.indexOf('already active') !== -1 || low.indexOf('parked') !== -1)) {
            sendWithLane('steer').then(function (retryRes) { finishSubmit(retryRes, 'steer'); });
            return;
          }
          if (laneSent === 'steer' && low.indexOf('no active turn') !== -1) {
            sendWithLane('immediate').then(function (retryRes) { finishSubmit(retryRes, 'immediate'); });
            return;
          }
        }
        finishSubmit(res, laneSent);
      });
    });
  }

  window.addEventListener('keydown', function (e) {
    var vdlg = document.getElementById('dlg-visual');
    if (vdlg && vdlg.open && modalVis.activeSvg && modalVis.stageEl) {
      if (e.key === '+' || e.key === '=') { e.preventDefault(); zoomModalBy(1.25); return; }
      if (e.key === '-') { e.preventDefault(); zoomModalBy(0.8); return; }
      if (e.key === '0') { e.preventDefault(); resetModalView(false); return; }
      if (e.key === '1') { e.preventDefault(); setModalZoom(1.0, true); return; }
      if (e.key === 'ArrowLeft') { e.preventDefault(); panModalBy(-48, 0); return; }
      if (e.key === 'ArrowRight') { e.preventDefault(); panModalBy(48, 0); return; }
      if (e.key === 'ArrowUp') { e.preventDefault(); panModalBy(0, -48); return; }
      if (e.key === 'ArrowDown') { e.preventDefault(); panModalBy(0, 48); return; }
    }
    if ((e.key === 'Enter' || e.key === ' ') && e.target && e.target.hasAttribute && e.target.hasAttribute('data-vg-detail')) {
      e.preventDefault();
      handleVisualClick(e.target);
      return;
    }
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      var dlg = document.getElementById('dlg-palette');
      if (dlg && dlg.open) { dlg.close(); }
      else openSingleDialog('dlg-palette');
    }
  });

  document.addEventListener('keydown', function (e) {
    if (e.key === 'Escape' && modalStack.length > 1) {
      var topKey = modalStack[modalStack.length - 1];
      var topDlg = document.getElementById(topKey.replace(/^#/, ''));
      if (topDlg && topDlg.open && topDlg.close) {
        e.preventDefault();
        e.stopPropagation();
        topDlg.close();
        return;
      }
    }
  }, true);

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

  function ensureSseWatchdog() {
    if (sseWatchdogTimer == null && typeof setInterval === 'function') {
      sseWatchdogTimer = setInterval(checkSseHealth, 5000);
    }
  }

  function closeSseCleanly() {
    if (sseRetryTimer != null) {
      clearTimeout(sseRetryTimer);
      sseRetryTimer = null;
    }
    if (sseWatchdogTimer != null) {
      if (typeof clearInterval === 'function') clearInterval(sseWatchdogTimer);
      sseWatchdogTimer = null;
    }
    if (sseSource) {
      try { sseSource.close(); } catch (_) {}
      sseSource = null;
    }
  }

  function scheduleSseReconnect() {
    if (state.view === 'home' || state.inactive) return;
    if (sseRetryTimer != null) return;
    var backoff = SM.nextSseBackoffMs(sseFailCount);
    sseFailCount += 1;
    if (backoff.fallbackSnapshot) {
      syncSnapshotInPlace();
    }
    sseRetryTimer = setTimeout(function () {
      sseRetryTimer = null;
      connectSse();
    }, backoff.delayMs);
  }

  function connectSse() {
    if (state.view === 'home' || state.inactive || typeof EventSource === 'undefined') return;
    closeSseCleanly();
    try {
      var src = new EventSource('/api/v1/events?work_item_id=' + encodeURIComponent(state.wid) + '&since_seq=' + cursorSeq);
      sseSource = src;
      ensureSseWatchdog();
      src.onopen = function () {
        if (sseSource !== src || state.inactive) return;
        lastSseActivityMs = Date.now();
        sseFailCount = 0;
        dispatch({ type: 'SSE_CONN_STATE', state: 'open' });
      };
      src.onerror = function () {
        if (sseSource !== src || state.inactive) return;
        closeSseCleanly();
        dispatch({ type: 'SSE_CONN_STATE', state: 'reconnecting' });
        scheduleSseReconnect();
      };
      src.addEventListener('inactive', function (ev) {
        var activeWid = '';
        try { activeWid = JSON.parse(ev.data).active_work_item_id || ''; } catch (_) {}
        closeSseCleanly();
        dispatch({ type: 'SESSION_INACTIVE', activeWid: activeWid });
      });
      src.addEventListener('heartbeat', function (ev) {
        lastSseActivityMs = Date.now();
        sseFailCount = 0;
        try {
          var hb = JSON.parse(ev.data || '{}');
          if (hb && hb.seq != null) cursorSeq = Math.max(cursorSeq, Number(hb.seq));
        } catch (_) {}
        if (state.connState !== 'open' && !state.inactive) {
          dispatch({ type: 'SSE_CONN_STATE', state: 'open' });
        }
      });
      src.addEventListener('surface', function (ev) {
        lastSseActivityMs = Date.now();
        sseFailCount = 0;
        try { handleSurfaceEvent(JSON.parse(ev.data)); } catch (_) {}
      });
      src.addEventListener('wakeup', function () {
        lastSseActivityMs = Date.now();
        if (!state.inactive) syncSnapshotInPlace();
      });
      src.addEventListener('resync', function () {
        lastSseActivityMs = Date.now();
        if (!state.inactive) syncSnapshotInPlace();
      });
    } catch (_) {
      scheduleSseReconnect();
    }
  }

  function checkSseHealth() {
    if (state.view === 'home' || state.inactive) return;
    if (typeof document !== 'undefined' && document.visibilityState && document.visibilityState !== 'visible') return;
    if (SM.isSseStale(lastSseActivityMs, Date.now(), 25000)) {
      closeSseCleanly();
      dispatch({ type: 'SSE_CONN_STATE', state: 'reconnecting' });
      lastSseActivityMs = Date.now();
      connectSse();
    }
  }

  if (state.view !== 'home') {
    connectSse();
    if (typeof window !== 'undefined' && window.addEventListener) {
      window.addEventListener('pagehide', closeSseCleanly);
      window.addEventListener('beforeunload', closeSseCleanly);
    }
    if (typeof document !== 'undefined' && document.addEventListener) {
      document.addEventListener('visibilitychange', function () {
        if (document.visibilityState === 'visible') checkSseHealth();
      });
    }
    ensureSseWatchdog();
  }

  var tracePipeSig = '';
  var READ_INSPECT_NAMES = {
    list_dir: 1, find_files: 1, read_file: 1, read_batch: 1,
    grep_search: 1, ast_outline: 1, diff_status: 1, realms_query: 1, arena_slice: 1
  };

  function scheduleTracePipeline() {
    var slots = document.querySelectorAll('[data-trace-pipeline]');
    if (!slots.length || state.view === 'home') return;
    var prof = SM.normalizeProfileSlug ? SM.normalizeProfileSlug(state.modelId) : (state.modelId || 'local-only');
    var running = sessionRuns.filter(function (r) { return r.running; }).length;
    var errCount = sessionRuns.filter(function (r) { return r.isErr; }).length;
    var toolSt = errCount > 0 ? 'warn' : (running > 0 ? 'active' : (sessionRuns.length ? 'ok' : 'planned'));
    var streamSt = state.turnStatus === 'active' ? 'active' : (state.turnStatus === 'parked' ? 'warn' : (state.hasTurns ? 'ok' : 'planned'));
    var verifySt = sessionEvidence.length ? 'ok' : 'planned';
    var steps = [
      { id: 'r', label: 'Route', subtitle: prof, status: 'ok' },
      { id: 't', label: 'Tools', subtitle: sessionRuns.length + ' calls', status: toolSt },
      { id: 's', label: 'Stream', subtitle: state.turnStatus, status: streamSt },
      { id: 'v', label: 'Verify', subtitle: sessionEvidence.length + ' ev', status: verifySt }
    ];
    var payload = { title: 'Turn · ' + prof, spec: { kind: 'pipeline', direction: 'lr', steps: steps } };
    var sig = JSON.stringify(payload);
    if (sig === tracePipeSig) return;
    tracePipeSig = sig;
    postJson('/api/v1/visual/render', payload).then(function (res) {
      if (!res.ok || !res.data || !res.data.html) return;
      slots.forEach(function (slot) {
        slot.textContent = '';
        slot.appendChild(sanitizeVisualFragment(res.data.html));
      });
    });
  }

  function isCollapsibleReadRow(el) {
    if (!el || el.tagName !== 'DETAILS' || !el.classList.contains('tool-row')) return false;
    if (el.classList.contains('tool-burst') || !el.hasAttribute('data-call-id')) return false;
    var g = el.querySelector('[data-role="glyph"]');
    var n = el.querySelector('[data-role="name"]');
    if (!g || !n || g.textContent !== '✓') return false;
    return Boolean(READ_INSPECT_NAMES[n.textContent || '']);
  }

  function foldReadBursts() {
    if (!streamEl) return;
    var children = Array.prototype.slice.call(streamEl.children);
    var run = [];
    function flush() {
      if (run.length < 3) { run = []; return; }
      var first = run[0];
      var det = document.createElement('details');
      det.className = 'tool-row tool-burst';
      det.setAttribute('data-role', 'tool-burst');
      var sum = document.createElement('summary');
      sum.className = 'tool-summary';
      var g = document.createElement('span');
      g.className = 'ok-txt';
      g.textContent = '✓';
      var nm = document.createElement('span');
      nm.className = 'mono tool-name';
      nm.textContent = 'Explored ' + run.length + ' workspace items';
      var pr = document.createElement('span');
      pr.className = 'meta mono tool-preview';
      pr.textContent = 'click to expand';
      var ch = document.createElement('span');
      ch.className = 'meta mono tool-chev';
      ch.setAttribute('aria-hidden', 'true');
      ch.textContent = '▸';
      sum.appendChild(g); sum.appendChild(nm); sum.appendChild(pr); sum.appendChild(ch);
      var body = document.createElement('div');
      body.className = 'tool-burst-body';
      streamEl.insertBefore(det, first);
      run.forEach(function (el) { body.appendChild(el); });
      det.appendChild(sum);
      det.appendChild(body);
      run = [];
    }
    children.forEach(function (el) {
      if (isCollapsibleReadRow(el)) run.push(el);
      else flush();
    });
    flush();
  }

  var modalVis = {
    lrSvg: null,
    tbSvg: null,
    orient: 'lr',
    natW: 160,
    natH: 96,
    vx: 0,
    vy: 0,
    zoom: 1,
    pointers: {},
    dragStart: null,
    didPan: false,
    pinchDist: 0,
    pinchMid: null,
    stageEl: null,
    activeSvg: null
  };

  function resetModalVisState() {
    modalVis.lrSvg = null;
    modalVis.tbSvg = null;
    modalVis.activeSvg = null;
    modalVis.stageEl = null;
    modalVis.pointers = {};
    modalVis.dragStart = null;
    modalVis.didPan = false;
    modalVis.pinchDist = 0;
    modalVis.pinchMid = null;
  }

  ['dlg-palette', 'dlg-sessions', 'dlg-inspector', 'dlg-settings', 'dlg-visual'].forEach(function (dlgId) {
    var dlg = document.getElementById(dlgId);
    if (!dlg) return;
    var key = '#' + dlgId;
    function onDialogDismiss() {
      if (dlgId === 'dlg-visual') resetModalVisState();
      var popped = SM.popModal(modalStack, key);
      modalStack = popped.stack;
      if (popped.restore) {
        focusTopModal(popped.restore);
      } else {
        var ret = modalReturnFocus[key];
        delete modalReturnFocus[key];
        if (ret && ret.isConnected !== false && ret.focus) ret.focus();
      }
    }
    dlg.addEventListener('close', onDialogDismiss);
    dlg.addEventListener('cancel', function (ev) {
      if (modalStack.length && modalStack[modalStack.length - 1] !== key) {
        if (ev && ev.preventDefault) ev.preventDefault();
        return;
      }
      if (dlgId === 'dlg-visual') resetModalVisState();
    });
  });

  function getSvgNaturalSize(svg) {
    if (!svg) return { w: 160, h: 96 };
    var dw = Number(svg.getAttribute('data-vg-w') || '0');
    var dh = Number(svg.getAttribute('data-vg-h') || '0');
    if (dw > 0 && dh > 0) return { w: dw, h: dh };
    var vb = (svg.getAttribute('viewBox') || '').trim().split(/\s+/).map(Number);
    if (vb.length === 4 && vb[2] > 0 && vb[3] > 0) return { w: vb[2], h: vb[3] };
    return { w: 160, h: 96 };
  }

  function exportVisualSvg(card) {
    var svg = card ? (card.querySelector('.vg-lr') || card.querySelector('svg')) : null;
    if (!svg) return;
    var clone = svg.cloneNode(true);
    var nat = getSvgNaturalSize(svg);
    if (svg.hasAttribute('data-vg-w') && svg.hasAttribute('data-vg-h')) {
      clone.setAttribute('viewBox', '0 0 ' + nat.w + ' ' + nat.h);
    }
    var cs = getComputedStyle(root);
    function tok(name) { return cs.getPropertyValue(name).trim(); }
    var cssText = [
      'svg{background:' + tok('--bg-canvas') + ';}',
      '.vg-grid-dot{fill:' + tok('--border-hairline') + ';opacity:0.55;}',
      '.vg-box{fill:' + tok('--bg-panel') + ';stroke:' + tok('--border-hairline') + ';stroke-width:1;}',
      '.vg-group-box{fill:' + tok('--bg-panel') + ';stroke:' + tok('--border-hairline') + ';stroke-width:1;}',
      '.vg-group-hdr-bg{fill:' + tok('--bg-elevated') + ';stroke:none;}',
      '.vg-group-sep{stroke:' + tok('--border-hairline') + ';stroke-width:1;}',
      '.vg-group-label{fill:' + tok('--fg-muted') + ';font-family:monospace;font-size:11px;font-weight:600;text-transform:uppercase;letter-spacing:0.06em;}',
      '.vg-svg-sub,.vg-edge-lbl{fill:' + tok('--fg-muted') + ';font-family:monospace;font-size:11px;}',
      '.vg-svg-title{fill:' + tok('--fg-primary') + ';font-family:sans-serif;font-size:13px;font-weight:600;}',
      '.vg-rail-neutral{fill:' + tok('--border-hairline') + ';}',
      '.vg-rail-ok{fill:' + tok('--state-ok') + ';}',
      '.vg-rail-active{fill:' + tok('--accent-primary') + ';}',
      '.vg-rail-warn{fill:' + tok('--state-warn') + ';}',
      '.vg-rail-err{fill:' + tok('--state-err') + ';}',
      '.vg-rail-planned{fill:' + tok('--fg-muted') + ';}',
      '.vg-edge{fill:none;stroke:' + tok('--fg-muted') + ';stroke-width:1.4;stroke-linecap:round;stroke-linejoin:round;}',
      '.vg-edge-ok,.vg-svg-node.vg-st-ok .vg-box{stroke:' + tok('--state-ok') + ';}',
      '.vg-edge-active,.vg-svg-node.vg-st-active .vg-box{stroke:' + tok('--accent-primary') + ';}',
      '.vg-edge-warn,.vg-svg-node.vg-st-warn .vg-box{stroke:' + tok('--state-warn') + ';}',
      '.vg-edge-err,.vg-svg-node.vg-st-err .vg-box{stroke:' + tok('--state-err') + ';}',
      '.vg-edge.is-dashed{stroke-dasharray:5 3;}',
      '.vg-port-dot{stroke:' + tok('--bg-canvas') + ';stroke-width:1;}',
      '.vg-arrow-head{fill:' + tok('--fg-muted') + ';}',
      '.vg-head-ok,.vg-dot-ok{fill:' + tok('--state-ok') + ';}',
      '.vg-head-active,.vg-dot-active{fill:' + tok('--accent-primary') + ';}',
      '.vg-head-warn,.vg-dot-warn{fill:' + tok('--state-warn') + ';}',
      '.vg-head-err,.vg-dot-err{fill:' + tok('--state-err') + ';}',
      '.vg-dot-neutral,.vg-dot-planned{fill:' + tok('--fg-muted') + ';}',
      '.vg-edge-lbl-bg{fill:' + tok('--bg-canvas') + ';stroke:' + tok('--border-hairline') + ';stroke-width:1;}'
    ].join('');
    var defs = clone.querySelector('defs');
    if (!defs) {
      defs = document.createElementNS('http://www.w3.org/2000/svg', 'defs');
      clone.insertBefore(defs, clone.firstChild);
    }
    var styleNode = document.createElementNS('http://www.w3.org/2000/svg', 'style');
    styleNode.textContent = cssText;
    defs.insertBefore(styleNode, defs.firstChild);
    var xml = new XMLSerializer().serializeToString(clone);
    var blob = new Blob([xml], { type: 'image/svg+xml;charset=utf-8' });
    var url = URL.createObjectURL(blob);
    var a = document.createElement('a');
    a.href = url;
    var titleEl = card.querySelector('.vg-title');
    var slug = (titleEl ? titleEl.textContent : 'visual').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'visual';
    a.download = slug + '.svg';
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(function () { URL.revokeObjectURL(url); }, 1000);
  }

  function stageSize() {
    if (modalVis.stageEl && modalVis.stageEl.getBoundingClientRect) {
      var r = modalVis.stageEl.getBoundingClientRect();
      if (r.width > 10 && r.height > 10) return { w: r.width, h: r.height };
    }
    var vw = typeof window.innerWidth === 'number' ? window.innerWidth : 375;
    var vh = typeof window.innerHeight === 'number' ? window.innerHeight : 640;
    return { w: Math.max(240, vw), h: Math.max(240, vh - 140) };
  }

  function clampModalViewBox() {
    var sz = stageSize();
    var vw = sz.w / modalVis.zoom;
    var vh = sz.h / modalVis.zoom;
    var padX = Math.max(40, modalVis.natW * 0.25);
    var padY = Math.max(40, modalVis.natH * 0.25);
    var minX = -padX;
    var maxX = modalVis.natW - vw + padX;
    var minY = -padY;
    var maxY = modalVis.natH - vh + padY;
    if (vw >= modalVis.natW) modalVis.vx = (modalVis.natW - vw) / 2;
    else modalVis.vx = Math.max(minX, Math.min(maxX, modalVis.vx));
    if (vh >= modalVis.natH) modalVis.vy = (modalVis.natH - vh) / 2;
    else modalVis.vy = Math.max(minY, Math.min(maxY, modalVis.vy));
  }

  function applyModalViewBox() {
    if (!modalVis.activeSvg) return;
    clampModalViewBox();
    var sz = stageSize();
    var vw = sz.w / modalVis.zoom;
    var vh = sz.h / modalVis.zoom;
    modalVis.activeSvg.setAttribute(
      'viewBox',
      modalVis.vx.toFixed(1) + ' ' + modalVis.vy.toFixed(1) + ' ' + vw.toFixed(1) + ' ' + vh.toFixed(1)
    );
  }

  function resetModalView(preferReadable) {
    var sz = stageSize();
    var fitZoom = Math.min(sz.w / modalVis.natW, sz.h / modalVis.natH);
    fitZoom = Math.max(0.35, Math.min(2.0, fitZoom));
    if (preferReadable && fitZoom < 0.78) {
      modalVis.zoom = 1.0;
      modalVis.vx = (modalVis.natW - sz.w) / 2;
      modalVis.vy = 0;
    } else {
      modalVis.zoom = fitZoom;
      modalVis.vx = (modalVis.natW - sz.w / modalVis.zoom) / 2;
      modalVis.vy = (modalVis.natH - sz.h / modalVis.zoom) / 2;
    }
    applyModalViewBox();
  }

  function setModalZoom(nextZoom, anchorTop) {
    var sz = stageSize();
    var clamped = Math.max(0.35, Math.min(4.0, nextZoom));
    if (anchorTop) {
      modalVis.zoom = clamped;
      modalVis.vx = (modalVis.natW - sz.w / clamped) / 2;
      modalVis.vy = 0;
    } else {
      var cx = modalVis.vx + (sz.w / modalVis.zoom) / 2;
      var cy = modalVis.vy + (sz.h / modalVis.zoom) / 2;
      modalVis.zoom = clamped;
      modalVis.vx = cx - (sz.w / clamped) / 2;
      modalVis.vy = cy - (sz.h / clamped) / 2;
    }
    applyModalViewBox();
  }

  function zoomModalAt(factor, clientX, clientY) {
    if (!modalVis.stageEl || !modalVis.stageEl.getBoundingClientRect) {
      zoomModalBy(factor);
      return;
    }
    var r = modalVis.stageEl.getBoundingClientRect();
    var lx = clientX - r.left;
    var ly = clientY - r.top;
    var wx = modalVis.vx + lx / modalVis.zoom;
    var wy = modalVis.vy + ly / modalVis.zoom;
    var nextZoom = Math.max(0.35, Math.min(4.0, modalVis.zoom * factor));
    modalVis.zoom = nextZoom;
    modalVis.vx = wx - lx / nextZoom;
    modalVis.vy = wy - ly / nextZoom;
    applyModalViewBox();
  }

  function zoomModalBy(factor) {
    setModalZoom(modalVis.zoom * factor, false);
  }

  function panModalBy(dxPx, dyPx) {
    modalVis.vx += dxPx / modalVis.zoom;
    modalVis.vy += dyPx / modalVis.zoom;
    applyModalViewBox();
  }

  function syncModalOrientButtons() {
    document.querySelectorAll('[data-vg-orient]').forEach(function (btn) {
      var on = btn.getAttribute('data-vg-orient') === modalVis.orient;
      btn.classList.toggle('is-active', on);
      btn.setAttribute('aria-pressed', on ? 'true' : 'false');
    });
  }

  function mountModalOrientation(orient, preferReadable) {
    if (!modalVis.stageEl) return;
    modalVis.orient = orient === 'tb' ? 'tb' : 'lr';
    var chosen = modalVis.orient === 'tb' ? modalVis.tbSvg : modalVis.lrSvg;
    if (!chosen) chosen = modalVis.lrSvg || modalVis.tbSvg;
    if (!chosen) return;
    var clone = chosen.cloneNode(true);
    var nat = getSvgNaturalSize(clone);
    modalVis.natW = nat.w;
    modalVis.natH = nat.h;
    modalVis.stageEl.textContent = '';
    modalVis.stageEl.appendChild(clone);
    modalVis.activeSvg = clone;
    syncModalOrientButtons();
    resetModalView(preferReadable);
  }

  function activePointerList() {
    return Object.keys(modalVis.pointers).map(function (k) { return modalVis.pointers[k]; });
  }

  function bindModalStageGestures(stage) {
    stage.addEventListener('pointerdown', function (e) {
      if (e.button !== undefined && e.button !== 0 && e.pointerType === 'mouse') return;
      modalVis.pointers[String(e.pointerId)] = { x: e.clientX, y: e.clientY };
      var pts = activePointerList();
      if (pts.length === 1) {
        modalVis.didPan = false;
        modalVis.dragStart = { x: e.clientX, y: e.clientY, vx: modalVis.vx, vy: modalVis.vy };
        modalVis.pinchDist = 0;
      } else if (pts.length === 2) {
        var dx = pts[1].x - pts[0].x;
        var dy = pts[1].y - pts[0].y;
        modalVis.pinchDist = Math.hypot(dx, dy);
        modalVis.pinchMid = { x: (pts[0].x + pts[1].x) / 2, y: (pts[0].y + pts[1].y) / 2 };
        modalVis.didPan = true;
      }
      if (stage.setPointerCapture) {
        try { stage.setPointerCapture(e.pointerId); } catch (_) {}
      }
    });
    stage.addEventListener('pointermove', function (e) {
      var key = String(e.pointerId);
      if (!modalVis.pointers[key]) return;
      modalVis.pointers[key] = { x: e.clientX, y: e.clientY };
      var pts = activePointerList();
      if (pts.length === 1 && modalVis.dragStart) {
        var dx = e.clientX - modalVis.dragStart.x;
        var dy = e.clientY - modalVis.dragStart.y;
        if (!modalVis.didPan && Math.hypot(dx, dy) > 6) {
          modalVis.didPan = true;
          stage.classList.add('is-panning');
        }
        if (modalVis.didPan) {
          modalVis.vx = modalVis.dragStart.vx - dx / modalVis.zoom;
          modalVis.vy = modalVis.dragStart.vy - dy / modalVis.zoom;
          applyModalViewBox();
        }
      } else if (pts.length === 2) {
        var dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        var midX = (pts[0].x + pts[1].x) / 2;
        var midY = (pts[0].y + pts[1].y) / 2;
        if (modalVis.pinchDist > 8 && dist > 8) {
          zoomModalAt(dist / modalVis.pinchDist, midX, midY);
        }
        modalVis.pinchDist = dist;
        modalVis.pinchMid = { x: midX, y: midY };
      }
    });
    function releasePointer(e) {
      delete modalVis.pointers[String(e.pointerId)];
      var pts = activePointerList();
      if (pts.length === 1) {
        modalVis.dragStart = { x: pts[0].x, y: pts[0].y, vx: modalVis.vx, vy: modalVis.vy };
        modalVis.pinchDist = 0;
      } else if (pts.length === 0) {
        modalVis.dragStart = null;
        modalVis.pinchDist = 0;
        stage.classList.remove('is-panning');
        setTimeout(function () { modalVis.didPan = false; }, 0);
      }
    }
    stage.addEventListener('pointerup', releasePointer);
    stage.addEventListener('pointercancel', releasePointer);
    stage.addEventListener('wheel', function (e) {
      if (!modalVis.activeSvg) return;
      e.preventDefault();
      zoomModalAt(e.deltaY < 0 ? 1.15 : 0.87, e.clientX, e.clientY);
    }, { passive: false });
    stage.addEventListener('dblclick', function () {
      if (modalVis.zoom > 1.2) resetModalView(false);
      else setModalZoom(1.5, false);
    });
  }

  function handleVisualClick(t) {
    if (t.hasAttribute('data-vg-toggle-view')) {
      var vcard = t.closest('.visual-card');
      if (!vcard) return true;
      var curView = vcard.getAttribute('data-vg-view');
      var outlineEl = vcard.querySelector('.vg-graph-outline');
      var isOutlineNow = curView === 'outline';
      if (!curView && outlineEl) {
        isOutlineNow = getComputedStyle(outlineEl).display !== 'none';
      }
      var nextView = isOutlineNow ? 'diagram' : 'outline';
      vcard.setAttribute('data-vg-view', nextView);
      t.textContent = nextView === 'outline' ? 'Diagram' : 'Outline';
      t.setAttribute('aria-pressed', nextView === 'outline' ? 'true' : 'false');
      return true;
    }
    if (t.hasAttribute('data-vg-orient')) {
      mountModalOrientation(t.getAttribute('data-vg-orient'), true);
      return true;
    }
    if (t.hasAttribute('data-vg-zoom')) {
      var zAct = t.getAttribute('data-vg-zoom');
      if (zAct === 'in') zoomModalBy(1.25);
      else if (zAct === 'out') zoomModalBy(0.8);
      else if (zAct === 'fit') resetModalView(false);
      else if (zAct === 'one') setModalZoom(1.0, true);
      return true;
    }
    var vgNode = t.closest ? t.closest('[data-vg-detail]') : null;
    if (vgNode) {
      if (modalVis.didPan && vgNode.closest && vgNode.closest('.vg-modal-stage')) return true;
      var host = vgNode.closest('.visual-card') || vgNode.closest('#wb-visual-modal-body');
      var bar = host ? host.querySelector('[data-vg-detail-bar]') : null;
      if (bar) {
        var wasSel = vgNode.classList.contains('is-selected');
        host.querySelectorAll('[data-vg-detail].is-selected').forEach(function (el) {
          el.classList.remove('is-selected');
          el.setAttribute('aria-pressed', 'false');
        });
        if (wasSel) {
          bar.hidden = true;
          bar.textContent = '';
        } else {
          vgNode.classList.add('is-selected');
          vgNode.setAttribute('aria-pressed', 'true');
          var lbl = vgNode.getAttribute('data-vg-label') || '';
          var st = vgNode.getAttribute('data-vg-status') || 'neutral';
          var det = vgNode.getAttribute('data-vg-detail') || '';
          bar.textContent = '[' + st + '] ' + lbl + (det && det !== lbl ? (' — ' + det) : '');
          bar.hidden = false;
        }
      }
      return true;
    }
    if (t.hasAttribute('data-vg-expand')) {
      var card = t.closest('.visual-card');
      var dlg = document.getElementById('dlg-visual');
      var body = document.getElementById('wb-visual-modal-body');
      var title = document.getElementById('wb-visual-modal-title');
      var tools = document.getElementById('wb-visual-modal-tools');
      if (!card || !dlg || !body) return true;
      var srcBody = card.querySelector('.vg-body');
      var srcTitle = card.querySelector('.vg-title');
      if (title) title.textContent = srcTitle ? srcTitle.textContent : 'Visual';
      body.textContent = '';
      var lrSrc = srcBody ? srcBody.querySelector('.vg-lr') : null;
      var tbSrc = srcBody ? srcBody.querySelector('.vg-tb') : null;
      var isGraph = Boolean(lrSrc || tbSrc);
      var expBtn = dlg.querySelector('[data-vg-export-svg="modal"]');
      if (expBtn) expBtn.hidden = !isGraph;
      if (tools) tools.hidden = !isGraph;
      if (isGraph) {
        body.setAttribute('data-vg-mode', 'graph');
        modalVis.lrSvg = lrSrc ? lrSrc.cloneNode(true) : null;
        modalVis.tbSvg = tbSrc ? tbSrc.cloneNode(true) : null;
        modalVis.pointers = {};
        modalVis.didPan = false;
        var stage = document.createElement('div');
        stage.className = 'vg-modal-stage';
        modalVis.stageEl = stage;
        bindModalStageGestures(stage);
        body.appendChild(stage);
        var dbarG = document.createElement('div');
        dbarG.className = 'vg-detail-bar meta mono';
        dbarG.setAttribute('data-vg-detail-bar', '1');
        dbarG.hidden = true;
        body.appendChild(dbarG);
        var hint = document.createElement('div');
        hint.className = 'vg-modal-hint meta mono';
        hint.textContent = 'Drag to pan · Pinch or +/- to zoom · Tap node for detail';
        body.appendChild(hint);
        var initOrient = (typeof window.innerWidth === 'number' && window.innerWidth < 768) ? 'tb' : 'lr';
        openSingleDialog('dlg-visual');
        var mountFn = function () { mountModalOrientation(initOrient, true); };
        if (typeof requestAnimationFrame === 'function') requestAnimationFrame(mountFn);
        else mountFn();
      } else {
        body.setAttribute('data-vg-mode', 'conceptual');
        modalVis.stageEl = null;
        modalVis.activeSvg = null;
        modalVis.lrSvg = null;
        modalVis.tbSvg = null;
        if (srcBody) body.appendChild(srcBody.cloneNode(true));
        var dbar = document.createElement('div');
        dbar.className = 'vg-detail-bar meta mono';
        dbar.setAttribute('data-vg-detail-bar', '1');
        dbar.hidden = true;
        body.appendChild(dbar);
        openSingleDialog('dlg-visual');
      }
      return true;
    }
    if (t.hasAttribute('data-vg-export-svg')) {
      var scope = t.getAttribute('data-vg-export-svg') === 'modal'
        ? document.getElementById('wb-visual-modal-body')
        : t.closest('.visual-card');
      exportVisualSvg(scope);
      return true;
    }
    return false;
  }

  function syncVisualToggleLabels() {
    document.querySelectorAll('.visual-card[data-vg-kind="graph"]').forEach(function (card) {
      if (card.hasAttribute('data-vg-view')) return;
      var btn = card.querySelector('[data-vg-toggle-view]');
      var outlineEl = card.querySelector('.vg-graph-outline');
      if (!btn || !outlineEl) return;
      var isOutlineNow = getComputedStyle(outlineEl).display !== 'none';
      btn.textContent = isOutlineNow ? 'Diagram' : 'Outline';
      btn.setAttribute('aria-pressed', isOutlineNow ? 'true' : 'false');
    });
  }

  hydrateRunsAndEvidenceFromDom();
  applyPerfPanelPref();
  applyTraceModelsPref();
  syncChrome();
  renderAllMarkdown();
  syncVisualToggleLabels();
  window.addEventListener('resize', syncVisualToggleLabels);
  foldReadBursts();
  scheduleTracePipeline();
  scrollToBottom(true);
  loadSessions();
  loadModels();
  collectObservedFiles();
})();
