/* Pure Sans-I/O UI state machines, delta retract, and inline Markdown parser (browser + Node testable). */
(function (root, factory) {
  var api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) root.MilieuSM = api;
})(typeof window !== 'undefined' ? window : null, function () {
  'use strict';

  function copy(obj, patch) {
    return Object.assign({}, obj, patch);
  }

  function isMidTurnStatus(status) {
    return status === 'active' || status === 'parked';
  }

  function defaultSubmitLane(status) {
    return isMidTurnStatus(status) ? 'steer' : 'immediate';
  }

  function kvPctBucket(pct) {
    if (pct == null || Number.isNaN(Number(pct))) return 0;
    var n = Math.min(100, Math.max(0, Math.round(Number(pct))));
    if (n === 0) return 0;
    return Math.max(5, Math.min(100, Math.round(n / 5) * 5));
  }

  function createInitialState(init) {
    var cfg = init || {};
    var view = cfg.view === 'home' ? 'home' : 'session';
    var turnStatus = cfg.turnStatus || (view === 'home' ? 'home' : 'idle');
    var tel = cfg.telemetry || {};
    var rawTid = cfg.activeTurnId;
    var activeTurnId = (rawTid != null && rawTid !== '' && !Number.isNaN(Number(rawTid))) ? Number(rawTid) : null;
    return {
      view: view,
      wid: String(cfg.wid || '1'),
      theme: cfg.theme === 'warm-light' ? 'warm-light' : 'dark',
      connState: view === 'home' ? 'idle' : 'connecting',
      inactive: false,
      sessionOp: 'idle',
      turnOp: 'idle',
      turnStatus: turnStatus,
      prevTurnStatus: null,
      activeTurnId: activeTurnId,
      hasTurns: Boolean(cfg.hasTurns),
      showStop: turnStatus === 'active',
      parked: turnStatus === 'parked',
      stageView: 'stream',
      mobileTab: view === 'home' ? 'home' : 'stream',
      settingNotice: '',
      posturePending: null,
      confirmedNobars: false,
      undoArmed: false,
      error: '',
      modelId: String(cfg.modelId || 'local-only'),
      reasoning: String(cfg.reasoning || 'auto'),
      posture: String(cfg.posture || 'ask-edits'),
      telemetry: {
        tokens: tel.tokens != null && tel.tokens !== '' ? Number(tel.tokens) : null,
        kvPct: tel.kvPct != null && tel.kvPct !== '' ? Number(tel.kvPct) : null,
        costUusd: tel.costUusd != null && tel.costUusd !== '' ? Number(tel.costUusd) : null
      }
    };
  }

  function reduceSessionOp(state, action) {
    if (action.type === 'SESSION_CREATE_START') {
      if (state.sessionOp !== 'idle') return state;
      return copy(state, { sessionOp: 'creating', error: '' });
    }
    if (action.type === 'SESSION_CREATE_OK') {
      return copy(state, {
        sessionOp: 'idle',
        view: 'session',
        wid: String(action.wid || state.wid),
        turnStatus: 'idle',
        prevTurnStatus: null,
        activeTurnId: null,
        hasTurns: false,
        showStop: false,
        parked: false,
        inactive: false,
        stageView: 'stream',
        mobileTab: 'stream',
        error: ''
      });
    }
    if (action.type === 'SESSION_CREATE_ERR') {
      return copy(state, {
        sessionOp: 'idle',
        error: String(action.message || 'Failed to create session')
      });
    }
    if (action.type === 'SESSION_SWITCH_ERR') {
      return copy(state, {
        sessionOp: 'idle',
        error: String(action.message || 'Failed to switch session')
      });
    }
    if (action.type === 'SESSION_INACTIVE') {
      return copy(state, {
        inactive: true,
        connState: 'inactive'
      });
    }
    if (action.type === 'SESSION_FOCUSED') {
      return copy(state, {
        inactive: false,
        connState: 'connecting'
      });
    }
    return state;
  }

  function reduceTurnState(state, action) {
    if (action.type === 'TURN_SUBMIT_START') {
      if (state.turnOp === 'sending') return state;
      return copy(state, {
        turnOp: 'sending',
        prevTurnStatus: state.turnStatus,
        turnStatus: 'sending',
        stageView: 'stream',
        mobileTab: state.view === 'home' ? 'home' : 'stream',
        undoArmed: false,
        error: ''
      });
    }
    if (action.type === 'TURN_SUBMIT_OK') {
      var prev = state.prevTurnStatus || 'idle';
      var nextStatus = action.lane === 'immediate' ? 'active' : prev;
      return copy(state, {
        turnOp: 'idle',
        prevTurnStatus: null,
        turnStatus: nextStatus,
        hasTurns: true,
        showStop: nextStatus === 'active',
        parked: nextStatus === 'parked'
      });
    }
    if (action.type === 'TURN_SUBMIT_ERR') {
      var msg = String(action.message || 'Failed to send message');
      var low = msg.toLowerCase();
      var restored = state.prevTurnStatus || (state.turnStatus === 'sending' ? 'idle' : state.turnStatus);
      var patch = {
        turnOp: 'idle',
        prevTurnStatus: null,
        turnStatus: restored,
        showStop: restored === 'active',
        parked: restored === 'parked',
        error: msg
      };
      if (low.indexOf('already active') !== -1) {
        patch.turnStatus = 'active';
        patch.showStop = true;
        patch.parked = false;
      } else if (low.indexOf('parked') !== -1) {
        patch.turnStatus = 'parked';
        patch.showStop = false;
        patch.parked = true;
      }
      return copy(state, patch);
    }
    if (action.type === 'SSE_CONN_STATE') {
      if (state.inactive && action.state !== 'open') return state;
      return copy(state, { connState: action.state === 'open' ? 'open' : 'reconnecting' });
    }
    if (action.type === 'SSE_EVENT') {
      var p = action.event || {};
      var kind = p.type || '';
      if (kind === 'turn_started') {
        return copy(state, {
          turnStatus: 'active',
          prevTurnStatus: null,
          activeTurnId: p.turn_id != null ? Number(p.turn_id) : state.activeTurnId,
          hasTurns: true,
          showStop: true,
          parked: false,
          undoArmed: false,
          error: ''
        });
      }
      if (kind === 'turn_parked') {
        return copy(state, {
          turnStatus: 'parked',
          prevTurnStatus: null,
          activeTurnId: p.turn_id != null ? Number(p.turn_id) : state.activeTurnId,
          hasTurns: true,
          showStop: false,
          parked: true,
          undoArmed: false
        });
      }
      if (kind === 'turn_done') {
        return copy(state, {
          turnStatus: p.status || 'sealed',
          prevTurnStatus: null,
          activeTurnId: null,
          hasTurns: true,
          showStop: false,
          parked: false
        });
      }
      if (kind === 'turn_stopped') {
        return copy(state, {
          turnStatus: 'stopped',
          prevTurnStatus: null,
          activeTurnId: null,
          hasTurns: true,
          showStop: false,
          parked: false
        });
      }
      if (kind === 'runtime_telemetry') {
        return copy(state, {
          telemetry: {
            tokens: p.total_tokens != null ? p.total_tokens : state.telemetry.tokens,
            kvPct: p.kv_total_pct != null ? p.kv_total_pct : state.telemetry.kvPct,
            costUusd: p.turn_cost_uusd != null ? Number(p.turn_cost_uusd) : null
          }
        });
      }
    }
    return state;
  }

  function reduceViewState(state, action) {
    if (action.type === 'STAGE_VIEW_SELECT') {
      if (state.view === 'home') return state;
      var sv = action.view === 'diff' ? 'diff' : 'stream';
      return copy(state, { stageView: sv, mobileTab: sv });
    }
    if (action.type === 'MOBILE_TAB_SELECT') {
      var tab = action.tab || 'stream';
      if (state.view === 'home' && tab === 'diff') return state;
      return copy(state, {
        mobileTab: tab,
        stageView: tab === 'diff' ? 'diff' : 'stream'
      });
    }
    return state;
  }

  function reduceSettingsState(state, action) {
    if (action.type === 'SETTING_CONFIRM_NOBARS') {
      return copy(state, { confirmedNobars: Boolean(action.checked), settingNotice: '' });
    }
    if (action.type === 'UNDO_ARM') {
      return copy(state, {
        undoArmed: true,
        settingNotice: 'Click Confirm Undo again within 5s to revert last turn.'
      });
    }
    if (action.type === 'UNDO_CANCEL') {
      return copy(state, { undoArmed: false, settingNotice: '' });
    }
    if (action.type === 'SETTING_APPLY_START') {
      if (action.setting === 'posture' && action.value === 'no-bars' && !state.confirmedNobars) {
        return copy(state, {
          posturePending: 'no-bars',
          undoArmed: false,
          settingNotice: 'Check confirmation box to enable no-bars mode.'
        });
      }
      return copy(state, {
        posturePending: null,
        undoArmed: false,
        settingNotice: 'Saving…',
        error: ''
      });
    }
    if (action.type === 'SETTING_APPLY_OK') {
      var patch = {
        undoArmed: false,
        settingNotice: String(action.notice || 'Saved'),
        error: ''
      };
      if (action.setting === 'model' && action.value) patch.modelId = String(action.value);
      if (action.setting === 'reasoning' && action.value) patch.reasoning = String(action.value);
      if (action.setting === 'posture' && action.value) patch.posture = String(action.value);
      return copy(state, patch);
    }
    if (action.type === 'SETTING_APPLY_ERR') {
      var msg = String(action.message || 'Setting update failed');
      var errPatch = { undoArmed: false, settingNotice: msg, error: msg };
      if (action.modelId != null) errPatch.modelId = String(action.modelId);
      if (action.reasoning != null) errPatch.reasoning = String(action.reasoning);
      if (action.posture != null) errPatch.posture = String(action.posture);
      return copy(state, errPatch);
    }
    if (action.type === 'SET_THEME') {
      return copy(state, { theme: action.theme === 'warm-light' ? 'warm-light' : 'dark' });
    }
    if (action.type === 'CLEAR_ERROR') {
      return copy(state, { error: '' });
    }
    return state;
  }

  function reduce(state, action) {
    if (!action || !action.type) return state;
    var next = reduceSessionOp(state, action);
    if (next !== state) return next;
    next = reduceTurnState(state, action);
    if (next !== state) return next;
    next = reduceViewState(state, action);
    if (next !== state) return next;
    return reduceSettingsState(state, action);
  }

  function retractDeltas(chunks, turnId, toSeq) {
    if (!Array.isArray(chunks)) return [];
    var limit = Number(toSeq || 0);
    var target = turnId != null ? String(turnId) : null;
    return chunks.filter(function (entry) {
      if (!entry) return false;
      var sameTurn = target == null || entry.turnId == null || String(entry.turnId) === target;
      return !(sameTurn && Number(entry.seq || 0) > limit);
    });
  }

  function isWs(ch) {
    return ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r';
  }

  function findClosingDelim(str, from, delim) {
    var dlen = delim.length;
    var i = from;
    while (i + dlen <= str.length) {
      if (str[i] === '`') {
        var cEnd = str.indexOf('`', i + 1);
        if (cEnd !== -1) { i = cEnd + 1; continue; }
      }
      if (dlen === 1 && str[i] === '*' && str[i + 1] === '*') {
        var bEnd = findClosingDelim(str, i + 2, '**');
        if (bEnd !== -1) { i = bEnd + 2; continue; }
      }
      if (str.slice(i, i + dlen) === delim) {
        var prevOk = i > from && !isWs(str[i - 1]);
        var exact = (dlen === 1) ? (str[i + 1] !== '*' && str[i - 1] !== '*') : true;
        if (prevOk && exact) return i;
      }
      i += 1;
    }
    return -1;
  }

  function pushText(nodes, s) {
    if (!s) return;
    if (nodes.length && nodes[nodes.length - 1].type === 'text') {
      nodes[nodes.length - 1].value += s;
    } else {
      nodes.push({ type: 'text', value: s });
    }
  }

  function parseInlineMd(raw) {
    var str = String(raw || '');
    var nodes = [];
    var i = 0;
    while (i < str.length) {
      if (str[i] === '`') {
        var cEnd = str.indexOf('`', i + 1);
        if (cEnd > i + 1 && str.slice(i + 1, cEnd).indexOf('\n') === -1) {
          nodes.push({ type: 'code', value: str.slice(i + 1, cEnd) });
          i = cEnd + 1;
          continue;
        }
      }
      if (str[i] === '[') {
        var rBr = str.indexOf(']', i + 1);
        if (rBr > i + 1 && str[rBr + 1] === '(') {
          var rPar = str.indexOf(')', rBr + 2);
          if (rPar > rBr + 2) {
            var href = str.slice(rBr + 2, rPar);
            if (/^https?:\/\/[^\s)]+$/.test(href)) {
              nodes.push({ type: 'link', href: href, children: parseInlineMd(str.slice(i + 1, rBr)) });
              i = rPar + 1;
              continue;
            }
          }
        }
      }
      if (str.slice(i, i + 3) === '***' && i + 3 < str.length && !isWs(str[i + 3])) {
        var biEnd = findClosingDelim(str, i + 3, '***');
        if (biEnd !== -1) {
          nodes.push({ type: 'strong', children: [{ type: 'em', children: parseInlineMd(str.slice(i + 3, biEnd)) }] });
          i = biEnd + 3;
          continue;
        }
      }
      if (str.slice(i, i + 2) === '**' && i + 2 < str.length && !isWs(str[i + 2])) {
        var bEnd = findClosingDelim(str, i + 2, '**');
        if (bEnd !== -1) {
          nodes.push({ type: 'strong', children: parseInlineMd(str.slice(i + 2, bEnd)) });
          i = bEnd + 2;
          continue;
        }
      }
      if (str[i] === '*' && str[i + 1] !== '*' && i + 1 < str.length && !isWs(str[i + 1])) {
        var eEnd = findClosingDelim(str, i + 1, '*');
        if (eEnd !== -1) {
          nodes.push({ type: 'em', children: parseInlineMd(str.slice(i + 1, eEnd)) });
          i = eEnd + 1;
          continue;
        }
      }
      pushText(nodes, str[i]);
      i += 1;
    }
    return nodes;
  }

  function matchFenceOpen(line) {
    var s = String(line || '');
    var bt = /^\s{0,3}(`{3,})([^`]*)$/.exec(s);
    if (bt) {
      var btLang = (bt[2] || '').trim().split(/\s+/)[0] || '';
      return { ch: '`', len: bt[1].length, lang: btLang.toLowerCase() };
    }
    var tl = /^\s{0,3}(~{3,})(.*)$/.exec(s);
    if (tl) {
      var tlLang = (tl[2] || '').trim().split(/\s+/)[0] || '';
      return { ch: '~', len: tl[1].length, lang: tlLang.toLowerCase() };
    }
    return null;
  }

  function isVisualFenceOpen(tail) {
    var norm = String(tail || '').replace(/\r\n/g, '\n');
    if (!norm) return false;
    var lines = norm.split('\n');
    var inFence = null;
    for (var i = 0; i < lines.length; i += 1) {
      if (!inFence) {
        var f = matchFenceOpen(lines[i]);
        if (f) inFence = f;
      } else if (isFenceClose(lines[i], inFence)) {
        inFence = null;
      }
    }
    return Boolean(inFence && inFence.lang === 'visual');
  }

  function isFenceClose(line, fence) {
    if (!fence) return false;
    var m = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(String(line || ''));
    return Boolean(m && m[1].charAt(0) === fence.ch && m[1].length >= fence.len);
  }

  function isTableSepLine(line) {
    return /^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(line || '');
  }

  function splitStreamingMarkdownBlocks(rawText) {
    var norm = String(rawText || '').replace(/\r\n/g, '\n');
    if (!norm) return { committedBlocks: [], tail: '' };
    var lines = norm.split('\n');
    var committed = [];
    var buf = [];
    var inFence = null;
    var inTable = false;

    function flushBuf() {
      if (buf.length) {
        committed.push(buf.join('\n'));
        buf = [];
      }
      inTable = false;
    }

    for (var i = 0; i < lines.length - 1; i += 1) {
      var line = lines[i];
      var trimmed = line.trim();
      if (inFence) {
        buf.push(line);
        if (isFenceClose(line, inFence)) {
          inFence = null;
          flushBuf();
        }
        continue;
      }
      if (inTable) {
        var tblFence = matchFenceOpen(line);
        if (!trimmed) {
          flushBuf();
          continue;
        }
        if (tblFence || line.indexOf('|') === -1) {
          flushBuf();
          if (tblFence) {
            inFence = tblFence;
            buf.push(line);
          } else {
            buf.push(line);
          }
          continue;
        }
        buf.push(line);
        continue;
      }
      if (!trimmed) {
        flushBuf();
        continue;
      }
      var openFence = matchFenceOpen(line);
      if (openFence) {
        if (buf.length) flushBuf();
        inFence = openFence;
        buf.push(line);
        continue;
      }
      if (buf.length >= 1 && buf[buf.length - 1].indexOf('|') !== -1 && isTableSepLine(line)) {
        if (buf.length > 1) {
          var headerLine = buf.pop();
          flushBuf();
          buf.push(headerLine);
        }
        inTable = true;
        buf.push(line);
        continue;
      }
      buf.push(line);
    }

    var rem = lines[lines.length - 1];
    if (rem.length > 0) {
      buf.push(rem);
    }
    return {
      committedBlocks: committed,
      tail: buf.join('\n')
    };
  }

  function splitStreamingMarkdownIncremental(rawText, cursorOffset) {
    var text = String(rawText || '');
    var start = Number(cursorOffset || 0);
    if (!start || start < 0 || Number.isNaN(start) || start > text.length) start = 0;
    var slice = text.slice(start);
    if (!slice) return { committedBlocks: [], nextOffset: start, tail: '' };

    var committed = [];
    var buf = [];
    var bufStarts = [];
    var inFence = null;
    var inTable = false;
    var safeEnd = 0;

    function flushBuf(commitEnd) {
      if (buf.length) {
        committed.push(buf.join('\n'));
        buf = [];
        bufStarts = [];
      }
      inTable = false;
      if (commitEnd > safeEnd) safeEnd = commitEnd;
    }

    var pos = 0;
    while (pos < slice.length) {
      var nlIdx = slice.indexOf('\n', pos);
      if (nlIdx === -1) break;
      var lineStart = pos;
      var lineEnd = nlIdx > pos && slice.charCodeAt(nlIdx - 1) === 13 ? nlIdx - 1 : nlIdx;
      var line = slice.slice(lineStart, lineEnd);
      var nextPos = nlIdx + 1;
      var trimmed = line.trim();

      if (inFence) {
        buf.push(line);
        bufStarts.push(lineStart);
        if (isFenceClose(line, inFence)) {
          inFence = null;
          flushBuf(nextPos);
        }
        pos = nextPos;
        continue;
      }
      if (inTable) {
        var tblFence = matchFenceOpen(line);
        if (!trimmed) {
          flushBuf(nextPos);
          pos = nextPos;
          continue;
        }
        if (tblFence || line.indexOf('|') === -1) {
          flushBuf(lineStart);
          if (tblFence) inFence = tblFence;
          buf.push(line);
          bufStarts.push(lineStart);
          pos = nextPos;
          continue;
        }
        buf.push(line);
        bufStarts.push(lineStart);
        pos = nextPos;
        continue;
      }
      if (!trimmed) {
        flushBuf(nextPos);
        pos = nextPos;
        continue;
      }
      var openFence = matchFenceOpen(line);
      if (openFence) {
        if (buf.length) flushBuf(lineStart);
        inFence = openFence;
        buf.push(line);
        bufStarts.push(lineStart);
        pos = nextPos;
        continue;
      }
      if (buf.length >= 1 && buf[buf.length - 1].indexOf('|') !== -1 && isTableSepLine(line)) {
        if (buf.length > 1) {
          var headerLine = buf.pop();
          var headerStart = bufStarts.pop();
          flushBuf(headerStart);
          buf.push(headerLine);
          bufStarts.push(headerStart);
        }
        inTable = true;
        buf.push(line);
        bufStarts.push(lineStart);
        pos = nextPos;
        continue;
      }
      buf.push(line);
      bufStarts.push(lineStart);
      pos = nextPos;
    }

    if (pos < slice.length) {
      var rem = slice.slice(pos);
      if (rem.length > 0 && rem.charCodeAt(rem.length - 1) === 13) {
        rem = rem.slice(0, rem.length - 1);
      }
      if (rem.length > 0) buf.push(rem);
    }

    return {
      committedBlocks: committed,
      nextOffset: start + safeEnd,
      tail: buf.join('\n')
    };
  }

  function pushModal(stack, id) {
    var list = Array.isArray(stack) ? stack.slice() : [];
    if (!id) return list;
    var clean = String(id);
    var idx = list.indexOf(clean);
    if (idx !== -1) list.splice(idx, 1);
    list.push(clean);
    return list;
  }

  function popModal(stack, closedId) {
    var list = Array.isArray(stack) ? stack.slice() : [];
    if (!list.length) return { stack: list, restore: null };
    if (closedId != null && list[list.length - 1] !== String(closedId)) {
      return { stack: list, restore: null };
    }
    list.pop();
    return {
      stack: list,
      restore: list.length ? list[list.length - 1] : null
    };
  }

  function isSseStale(lastActivityMs, nowMs, thresholdMs) {
    var limit = thresholdMs == null ? 10000 : Number(thresholdMs);
    var last = Number(lastActivityMs || 0);
    var now = Number(nowMs == null ? Date.now() : nowMs);
    return (now - last) >= limit;
  }

  function nextSseBackoffMs(attempt, jitterMs) {
    var n = Math.max(0, Math.floor(Number(attempt || 0)));
    var base = Math.min(4000, 1000 * Math.pow(2, Math.min(n, 2)));
    var jitter = jitterMs == null
      ? Math.floor(Math.random() * 500)
      : Math.max(0, Math.min(500, Math.floor(Number(jitterMs))));
    return {
      delayMs: base + jitter,
      fallbackSnapshot: n >= 3
    };
  }

  function virtualCloseFence(tail) {
    var norm = String(tail || '').replace(/\r\n/g, '\n');
    if (!norm) return '';
    var lines = norm.split('\n');
    var inFence = null;
    for (var i = 0; i < lines.length; i += 1) {
      if (!inFence) {
        var f = matchFenceOpen(lines[i]);
        if (f) inFence = f;
      } else if (isFenceClose(lines[i], inFence)) {
        inFence = null;
      }
    }
    if (!inFence) return norm;
    var closer = '';
    for (var k = 0; k < inFence.len; k += 1) closer += inFence.ch;
    return norm + '\n' + closer;
  }

  var SYSTEM_PROFILES = {
    'local-only': 'Local-Only · Zero-Egress Substrate',
    'egress-permitted': 'Egress-Permitted · Pooled Substrate',
    sovereign: 'Sovereign · Local Zero-Egress Funnel'
  };

  function stripModelPrefix(raw) {
    var s = String(raw || '').trim();
    if (!s) return '';
    s = s.replace(/^accounts\/fireworks\/(?:models|routers)\//i, '');
    s = s.replace(/^accounts\/[^/\s]+\/(?:models|routers)\//i, '');
    if (s.indexOf('/') !== -1) {
      var parts = s.split('/');
      s = String(parts[parts.length - 1] || '').trim();
    }
    return s;
  }

  function normalizeProfileSlug(raw) {
    var s = stripModelPrefix(raw);
    if (!s || !/^[A-Za-z0-9._:-]+$/.test(s)) return 'local-only';
    var lower = s.toLowerCase();
    if (lower === 'local-only' || lower === 'egress-permitted' || lower === 'sovereign') {
      return lower;
    }
    return s;
  }

  function formatModelLabel(m) {
    if (!m) return SYSTEM_PROFILES['local-only'];
    if (typeof m === 'string') {
      var slug = normalizeProfileSlug(m);
      if (SYSTEM_PROFILES[slug]) return SYSTEM_PROFILES[slug];
      return slug;
    }
    var idSlug = m.model_id ? normalizeProfileSlug(m.model_id) : '';
    if (idSlug && SYSTEM_PROFILES[idSlug]) {
      var cleanDisplay = String(m.display_name || '').trim();
      if (cleanDisplay && cleanDisplay.indexOf('accounts/') === -1) return cleanDisplay;
      return SYSTEM_PROFILES[idSlug];
    }
    var raw = String(m.display_name || m.model_id || '').trim();
    var label = stripModelPrefix(raw);
    if (!label && m.model_id) label = stripModelPrefix(m.model_id);
    if (!label) return SYSTEM_PROFILES['local-only'];
    if (m.context_window) {
      label += ' (' + Math.round(Number(m.context_window) / 1024) + 'k)';
    }
    return label;
  }

  var NOISY_OPENERS = [
    'can you please ', 'could you please ', 'would you please ',
    'can you ', 'could you ', 'would you ', 'i want you to ',
    'help me ', 'please ', "let's ", 'hey ', 'hi '
  ];
  var MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

  var PREAMBLE_TAGS = [
    '[Prior Session Handoff]',
    '[PRE_GROUNDED_LOCAL_CANON]',
    '[PRE_GROUNDED_EVIDENCE]',
    '[SUGGESTED_WEB_QUERIES]'
  ];

  function startsWithPreambleTag(s) {
    var t = String(s || '').trimStart();
    for (var i = 0; i < PREAMBLE_TAGS.length; i += 1) {
      if (t.indexOf(PREAMBLE_TAGS[i]) === 0) return true;
    }
    return false;
  }

  function stripPromptPreambles(raw) {
    var orig = String(raw || '');
    var rest = orig.replace(/\r\n/g, '\n').trimStart();
    var strippedAny = false;
    for (var iter = 0; iter < 16; iter += 1) {
      var trimmed = rest.trimStart();
      if (trimmed.indexOf('[Prior Session Handoff]') === 0) {
        strippedAny = true;
        var body = trimmed.slice('[Prior Session Handoff]'.length).replace(/^[\r\n]+/, '');
        var blocks = body.split('\n\n');
        var nextTagIdx = -1;
        for (var bi = 0; bi < blocks.length; bi += 1) {
          if (startsWithPreambleTag(blocks[bi])) { nextTagIdx = bi; break; }
        }
        var head = nextTagIdx >= 0 ? blocks.slice(0, nextTagIdx) : blocks;
        if (head.length <= 1) {
          rest = nextTagIdx >= 0 ? blocks.slice(nextTagIdx).join('\n\n') : '';
        } else {
          var lastH = -1;
          for (var hi = head.length - 1; hi >= 0; hi -= 1) {
            if (head[hi].trimStart().indexOf('## ') === 0) { lastH = hi; break; }
          }
          var splitIdx = lastH >= 0
            ? (head[lastH].indexOf('\n') === -1 && lastH + 2 < head.length ? lastH + 2 : lastH + 1)
            : 1;
          if (splitIdx > head.length) splitIdx = head.length;
          if (splitIdx < head.length) rest = blocks.slice(splitIdx).join('\n\n');
          else if (nextTagIdx >= 0) rest = blocks.slice(nextTagIdx).join('\n\n');
          else rest = '';
        }
      } else if (trimmed.indexOf('[PRE_GROUNDED_EVIDENCE]') === 0) {
        strippedAny = true;
        var eBlocks = trimmed.split('\n\n');
        var eIdx = 1;
        while (eIdx < eBlocks.length) {
          var eb = eBlocks[eIdx].trimStart();
          if (startsWithPreambleTag(eb)) break;
          if (eb.indexOf('### ') === 0 || eb.charAt(0) === '{') eIdx += 1;
          else break;
        }
        rest = eBlocks.slice(eIdx).join('\n\n');
      } else if (
        trimmed.indexOf('[PRE_GROUNDED_LOCAL_CANON]') === 0 ||
        trimmed.indexOf('[SUGGESTED_WEB_QUERIES]') === 0
      ) {
        strippedAny = true;
        var sep = trimmed.indexOf('\n\n');
        rest = sep >= 0 ? trimmed.slice(sep + 2) : '';
      } else {
        break;
      }
    }
    return strippedAny ? rest.trim() : orig;
  }

  function cleanSessionTitle(raw) {
    var clean = stripPromptPreambles(raw);
    var lines = String(clean || '').split('\n');
    var first = '';
    for (var li = 0; li < lines.length; li += 1) {
      if (lines[li].trim()) { first = lines[li].trim(); break; }
    }
    var s = first.replace(/\s+/g, ' ');
    if (!s) return '';
    var low = s.toLowerCase();
    for (var i = 0; i < NOISY_OPENERS.length; i += 1) {
      if (low.indexOf(NOISY_OPENERS[i]) === 0) {
        s = s.slice(NOISY_OPENERS[i].length).trim();
        break;
      }
    }
    if (!s) return '';
    s = s.charAt(0).toUpperCase() + s.slice(1);
    if (s.length > 44) {
      var cut = s.lastIndexOf(' ', 44);
      s = (cut >= 16 ? s.slice(0, cut) : s.slice(0, 44)).trim() + '…';
    }
    return s;
  }

  function sessionCategoryTag(cat) {
    if (cat === 'visual') return 'VIZ';
    if (cat === 'code') return 'CODE';
    if (cat === 'research') return 'RES';
    if (cat === 'empty') return 'IDLE';
    return 'CHAT';
  }

  function classifySession(s) {
    if (!s) return 'chat';
    var known = String(s.category || '').toLowerCase();
    if (known === 'visual' || known === 'code' || known === 'research' || known === 'empty' || known === 'chat') {
      return known;
    }
    if (s.turn_count === 0 && (s.turn_status || 'idle') === 'idle') return 'empty';
    var cleanTitle = stripPromptPreambles(s.display_title || '');
    var hay = (cleanTitle + ' ' + String(s.name || '')).toLowerCase();
    if (/emit_visual|diagram|visual|chart|mermaid|graph/.test(hay)) return 'visual';
    if (/\.rs|\.toml|\.js|\.css|\b(cargo|crate|bug|fix|patch|refactor|compile|test|code|function|git)\b/.test(hay)) return 'code';
    if (/research|compare|paper|arxiv|latest|what do|what is|what's|\bwhats\b|folks say|benchmark|verify|source|explain|overview|tell me about/.test(hay)) return 'research';
    return 'chat';
  }

  function pad2(n) {
    return n < 10 ? ('0' + n) : String(n);
  }

  function dayKey(d) {
    return d.getFullYear() * 10000 + (d.getMonth() + 1) * 100 + d.getDate();
  }

  function sessionDateBucket(tsMs, nowMs, turnStatus, isEmpty, isCurrent) {
    if (turnStatus === 'active' || turnStatus === 'parked') return 'active';
    if (isEmpty && !isCurrent) return 'empty';
    if (!tsMs) return 'today';
    var now = new Date(nowMs || Date.now());
    var dt = new Date(tsMs);
    var startNow = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    var startDt = new Date(dt.getFullYear(), dt.getMonth(), dt.getDate()).getTime();
    var diffDays = Math.round((startNow - startDt) / 86400000);
    if (diffDays <= 0) return 'today';
    if (diffDays === 1) return 'yesterday';
    if (diffDays <= 7) return 'week';
    return 'earlier';
  }

  function formatSessionDate(tsMs, nowMs) {
    var n = Number(tsMs || 0);
    if (!n) return 'just now';
    var now = new Date(nowMs || Date.now());
    var dt = new Date(n);
    var hm = pad2(dt.getHours()) + ':' + pad2(dt.getMinutes());
    var secs = Math.floor((now.getTime() - n) / 1000);
    var rel = secs < 60 ? 'just now' : (secs < 3600 ? (Math.floor(secs / 60) + 'm ago') : (Math.floor(secs / 3600) + 'h ago'));
    var todayKey = dayKey(now);
    var dtKey = dayKey(dt);
    var yest = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
    if (dtKey === todayKey) return hm + ' · ' + rel;
    if (dtKey === dayKey(yest)) return 'Yesterday · ' + hm;
    if (dt.getFullYear() === now.getFullYear()) return MONTHS[dt.getMonth()] + ' ' + dt.getDate() + ' · ' + hm;
    return dt.getFullYear() + '-' + pad2(dt.getMonth() + 1) + '-' + pad2(dt.getDate());
  }

  function groupSessionsForRail(sessions, nowMs, currentWid, filterQuery, filterCat) {
    var list = Array.isArray(sessions) ? sessions : [];
    var q = String(filterQuery || '').trim().toLowerCase();
    var wantCat = String(filterCat || 'all').trim().toLowerCase();
    var curId = currentWid != null ? String(currentWid) : '';
    var buckets = { active: [], today: [], yesterday: [], week: [], earlier: [] };
    var emptyItems = [];
    for (var i = 0; i < list.length; i += 1) {
      var s = list[i];
      if (!s) continue;
      var wid = String(s.work_item_id || '1');
      var cat = classifySession(s);
      if (wantCat && wantCat !== 'all' && cat !== wantCat) continue;
      var rawTitle = s.display_title || s.name || '';
      var hay = (rawTitle + ' ' + String(s.name || '') + ' ' + cat + ' ' + String(s.turn_status || '') + ' ' + wid).toLowerCase();
      if (q && hay.indexOf(q) === -1) continue;
      var ts = Number(s.last_activity_ms || s.created_ms || 0);
      var b = sessionDateBucket(ts, nowMs, s.turn_status || 'idle', cat === 'empty', Boolean(curId && wid === curId));
      var entry = copy(s, { _cat: cat, _ts: ts });
      if (b === 'empty') emptyItems.push(entry);
      else buckets[b].push(entry);
    }
    function cmp(a, b) {
      if (b._ts !== a._ts) return b._ts - a._ts;
      return String(a.work_item_id || '').localeCompare(String(b.work_item_id || ''));
    }
    var defs = [
      ['active', 'Active'],
      ['today', 'Today'],
      ['yesterday', 'Yesterday'],
      ['week', 'Last 7 Days'],
      ['earlier', 'Earlier']
    ];
    var groups = [];
    for (var j = 0; j < defs.length; j += 1) {
      var key = defs[j][0];
      if (buckets[key].length) {
        buckets[key].sort(cmp);
        groups.push({ key: key, label: defs[j][1], items: buckets[key] });
      }
    }
    emptyItems.sort(cmp);
    return { groups: groups, emptyItems: emptyItems };
  }

  return {
    createInitialState: createInitialState,
    reduce: reduce,
    retractDeltas: retractDeltas,
    parseInlineMd: parseInlineMd,
    matchFenceOpen: matchFenceOpen,
    isVisualFenceOpen: isVisualFenceOpen,
    isFenceClose: isFenceClose,
    splitStreamingMarkdownBlocks: splitStreamingMarkdownBlocks,
    splitStreamingMarkdownIncremental: splitStreamingMarkdownIncremental,
    pushModal: pushModal,
    popModal: popModal,
    isSseStale: isSseStale,
    nextSseBackoffMs: nextSseBackoffMs,
    virtualCloseFence: virtualCloseFence,
    formatModelLabel: formatModelLabel,
    normalizeProfileSlug: normalizeProfileSlug,
    kvPctBucket: kvPctBucket,
    isMidTurnStatus: isMidTurnStatus,
    defaultSubmitLane: defaultSubmitLane,
    stripPromptPreambles: stripPromptPreambles,
    cleanSessionTitle: cleanSessionTitle,
    classifySession: classifySession,
    sessionCategoryTag: sessionCategoryTag,
    formatSessionDate: formatSessionDate,
    groupSessionsForRail: groupSessionsForRail
  };
});
