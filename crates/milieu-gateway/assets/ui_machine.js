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
    var lane = (cfg.lane === 'steer' || cfg.lane === 'followup') && isMidTurnStatus(turnStatus) ? cfg.lane : 'immediate';
    return {
      view: view,
      wid: String(cfg.wid || '1'),
      theme: cfg.theme === 'warm-light' ? 'warm-light' : 'dark',
      lane: lane,
      connState: view === 'home' ? 'idle' : 'connecting',
      inactive: false,
      inactiveActiveWid: null,
      sessionOp: 'idle',
      turnOp: 'idle',
      turnStatus: turnStatus,
      prevTurnStatus: null,
      activeTurnId: activeTurnId,
      hasTurns: Boolean(cfg.hasTurns),
      showStop: turnStatus === 'active',
      parked: turnStatus === 'parked',
      openDialog: null,
      stageView: 'stream',
      mobileTab: view === 'home' ? 'home' : 'stream',
      settingBusy: false,
      settingNotice: '',
      posturePending: null,
      confirmedNobars: false,
      undoArmed: false,
      error: '',
      modelId: String(cfg.modelId || ''),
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
        inactiveActiveWid: null,
        stageView: 'stream',
        mobileTab: 'stream',
        openDialog: null,
        error: ''
      });
    }
    if (action.type === 'SESSION_CREATE_ERR') {
      return copy(state, {
        sessionOp: 'idle',
        error: String(action.message || 'Failed to create session')
      });
    }
    if (action.type === 'SESSION_SWITCH_START') {
      if (state.sessionOp !== 'idle') return state;
      return copy(state, { sessionOp: 'switching', error: '' });
    }
    if (action.type === 'SESSION_SWITCH_OK') {
      return copy(state, {
        sessionOp: 'idle',
        view: 'session',
        wid: String(action.wid || state.wid),
        inactive: false,
        inactiveActiveWid: null,
        openDialog: null,
        error: ''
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
        inactiveActiveWid: action.activeWid != null ? String(action.activeWid) : null,
        connState: 'inactive'
      });
    }
    if (action.type === 'SESSION_FOCUSED') {
      return copy(state, {
        inactive: false,
        inactiveActiveWid: null,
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
      var nextLane = isMidTurnStatus(nextStatus) ? (action.lane === 'followup' ? 'followup' : 'steer') : 'immediate';
      return copy(state, {
        turnOp: 'idle',
        prevTurnStatus: null,
        turnStatus: nextStatus,
        hasTurns: true,
        showStop: nextStatus === 'active',
        parked: nextStatus === 'parked',
        lane: nextLane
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
        lane: isMidTurnStatus(restored) ? state.lane : 'immediate',
        error: msg
      };
      if (low.indexOf('already active') !== -1) {
        patch.turnStatus = 'active';
        patch.showStop = true;
        patch.parked = false;
        patch.lane = 'steer';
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
          lane: 'steer',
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
          parked: false,
          lane: 'immediate'
        });
      }
      if (kind === 'turn_stopped') {
        return copy(state, {
          turnStatus: 'stopped',
          prevTurnStatus: null,
          activeTurnId: null,
          hasTurns: true,
          showStop: false,
          parked: false,
          lane: 'immediate'
        });
      }
      if (kind === 'runtime_telemetry') {
        return copy(state, {
          telemetry: {
            tokens: p.total_tokens != null ? p.total_tokens : state.telemetry.tokens,
            kvPct: p.kv_total_pct != null ? p.kv_total_pct : state.telemetry.kvPct,
            costUusd: p.turn_cost_uusd != null ? p.turn_cost_uusd : state.telemetry.costUusd
          }
        });
      }
    }
    return state;
  }

  function reduceDialogState(state, action) {
    if (action.type === 'DIALOG_OPEN') {
      return copy(state, { openDialog: String(action.id || '') || null });
    }
    if (action.type === 'DIALOG_CLOSE') {
      if (!action.id || state.openDialog === action.id) {
        return copy(state, { openDialog: null });
      }
      return state;
    }
    if (action.type === 'STAGE_VIEW_SELECT') {
      if (state.view === 'home') return state;
      var sv = action.view === 'diff' ? 'diff' : 'stream';
      return copy(state, { stageView: sv, mobileTab: sv, openDialog: null });
    }
    if (action.type === 'MOBILE_TAB_SELECT') {
      var tab = action.tab || 'stream';
      if (state.view === 'home' && tab === 'diff') return state;
      return copy(state, {
        mobileTab: tab,
        stageView: tab === 'diff' ? 'diff' : 'stream',
        openDialog: null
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
          settingBusy: false,
          posturePending: 'no-bars',
          undoArmed: false,
          settingNotice: 'Check confirmation box to enable no-bars mode.'
        });
      }
      return copy(state, {
        settingBusy: true,
        posturePending: null,
        undoArmed: false,
        settingNotice: 'Saving…',
        error: ''
      });
    }
    if (action.type === 'SETTING_APPLY_OK') {
      var patch = {
        settingBusy: false,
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
      return copy(state, { settingBusy: false, undoArmed: false, settingNotice: msg, error: msg });
    }
    if (action.type === 'SET_THEME') {
      return copy(state, { theme: action.theme === 'warm-light' ? 'warm-light' : 'dark' });
    }
    if (action.type === 'SET_LANE') {
      var want = (action.lane === 'steer' || action.lane === 'followup') ? action.lane : 'immediate';
      if ((want === 'steer' || want === 'followup') && !isMidTurnStatus(state.turnStatus)) {
        return copy(state, { lane: 'immediate' });
      }
      return copy(state, { lane: want });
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
    next = reduceDialogState(state, action);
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

  return {
    createInitialState: createInitialState,
    reduceSessionOp: reduceSessionOp,
    reduceTurnState: reduceTurnState,
    reduceDialogState: reduceDialogState,
    reduceSettingsState: reduceSettingsState,
    reduce: reduce,
    retractDeltas: retractDeltas,
    parseInlineMd: parseInlineMd,
    kvPctBucket: kvPctBucket,
    isMidTurnStatus: isMidTurnStatus
  };
});
