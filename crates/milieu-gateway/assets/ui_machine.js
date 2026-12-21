/* Pure Sans-I/O UI state machines for Milieu Workbench (browser + Node testable). */
(function (root, factory) {
  var api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) root.MilieuSM = api;
})(typeof window !== 'undefined' ? window : null, function () {
  'use strict';

  function copy(obj, patch) {
    return Object.assign({}, obj, patch);
  }

  function createInitialState(init) {
    var cfg = init || {};
    var view = cfg.view === 'home' ? 'home' : 'session';
    var turnStatus = cfg.turnStatus || (view === 'home' ? 'home' : 'idle');
    return {
      view: view,
      wid: String(cfg.wid || '1'),
      theme: cfg.theme === 'warm-light' ? 'warm-light' : 'dark',
      lane: cfg.lane || 'immediate',
      connState: view === 'home' ? 'idle' : 'connecting',
      sessionOp: 'idle',
      turnOp: 'idle',
      turnStatus: turnStatus,
      showStop: turnStatus === 'active',
      parked: turnStatus === 'parked',
      openDialog: null,
      mobileTab: view === 'home' ? 'home' : 'stream',
      settingBusy: false,
      settingNotice: '',
      posturePending: null,
      confirmedNobars: false,
      error: '',
      telemetry: { tokens: null, kvPct: null, costUusd: null }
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
        showStop: false,
        parked: false,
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
    return state;
  }

  function reduceTurnState(state, action) {
    if (action.type === 'TURN_SUBMIT_START') {
      if (state.turnOp === 'sending') return state;
      return copy(state, { turnOp: 'sending', turnStatus: 'sending', error: '' });
    }
    if (action.type === 'TURN_SUBMIT_OK') {
      var nextStatus = action.lane === 'immediate' ? 'active' : state.turnStatus;
      return copy(state, {
        turnOp: 'idle',
        turnStatus: nextStatus,
        showStop: nextStatus === 'active',
        lane: nextStatus === 'active' ? 'steer' : state.lane
      });
    }
    if (action.type === 'TURN_SUBMIT_ERR') {
      var msg = String(action.message || 'Failed to send message');
      var low = msg.toLowerCase();
      var patch = { turnOp: 'idle', error: msg };
      if (low.indexOf('already active') !== -1) {
        patch.turnStatus = 'active';
        patch.showStop = true;
        patch.lane = 'steer';
      } else if (low.indexOf('parked') !== -1) {
        patch.turnStatus = 'parked';
        patch.showStop = false;
        patch.parked = true;
      }
      return copy(state, patch);
    }
    if (action.type === 'SSE_CONN_STATE') {
      return copy(state, { connState: action.state === 'open' ? 'open' : 'reconnecting' });
    }
    if (action.type === 'SSE_EVENT') {
      var p = action.event || {};
      var kind = p.type || '';
      if (kind === 'turn_started') {
        return copy(state, {
          turnStatus: 'active',
          showStop: true,
          parked: false,
          lane: 'steer',
          error: ''
        });
      }
      if (kind === 'turn_parked') {
        return copy(state, { turnStatus: 'parked', showStop: false, parked: true });
      }
      if (kind === 'turn_done') {
        return copy(state, {
          turnStatus: p.status || 'sealed',
          showStop: false,
          parked: false,
          lane: 'immediate'
        });
      }
      if (kind === 'turn_stopped') {
        return copy(state, {
          turnStatus: 'stopped',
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
    if (action.type === 'MOBILE_TAB_SELECT') {
      var tab = action.tab || 'stream';
      if (state.view === 'home' && tab === 'diff') return state;
      return copy(state, { mobileTab: tab, openDialog: null });
    }
    return state;
  }

  function reduceSettingsState(state, action) {
    if (action.type === 'SETTING_CONFIRM_NOBARS') {
      return copy(state, { confirmedNobars: Boolean(action.checked), settingNotice: '' });
    }
    if (action.type === 'SETTING_APPLY_START') {
      if (action.setting === 'posture' && action.value === 'no-bars' && !state.confirmedNobars) {
        return copy(state, {
          settingBusy: false,
          posturePending: 'no-bars',
          settingNotice: 'Check confirmation box to enable no-bars mode.'
        });
      }
      return copy(state, { settingBusy: true, posturePending: null, settingNotice: 'Saving…', error: '' });
    }
    if (action.type === 'SETTING_APPLY_OK') {
      return copy(state, {
        settingBusy: false,
        settingNotice: String(action.notice || 'Saved'),
        error: ''
      });
    }
    if (action.type === 'SETTING_APPLY_ERR') {
      var msg = String(action.message || 'Setting update failed');
      return copy(state, { settingBusy: false, settingNotice: msg, error: msg });
    }
    if (action.type === 'SET_THEME') {
      return copy(state, { theme: action.theme === 'warm-light' ? 'warm-light' : 'dark' });
    }
    if (action.type === 'SET_LANE') {
      var lane = (action.lane === 'steer' || action.lane === 'followup') ? action.lane : 'immediate';
      return copy(state, { lane: lane });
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

  return {
    createInitialState: createInitialState,
    reduceSessionOp: reduceSessionOp,
    reduceTurnState: reduceTurnState,
    reduceDialogState: reduceDialogState,
    reduceSettingsState: reduceSettingsState,
    reduce: reduce
  };
});
