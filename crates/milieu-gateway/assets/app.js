(() => {
  let workItemId = document.documentElement.dataset.workItemId || "1";
  let lastSeq = Number(document.documentElement.dataset.cursorSeq || "0");
  let activeLane = "auto", activeWorkflow = "generalist", activeMode = "engineer";
  let turnStatus = document.documentElement.dataset.turnStatus || "idle";
  let activeTurnId = 0, nextSessionIdx = 2, nextReqId = Date.now(), resyncChain = Promise.resolve();
  let pendingTextDelta = "", pendingReasoningDelta = "", rafScheduled = false;
  let lastEventAt = Date.now(), activeEs = null;

  const $ = (id) => document.getElementById(id);
  const pocket = () => window.__HX_POCKET__ || null;
  const escapeHtml = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

  function formatCostUusd(cost) {
    if (typeof cost !== "number" || !Number.isFinite(cost)) return "—";
    if (cost === 0) return "$0.00";
    if (cost < 10000) return `$${(cost / 1000000).toFixed(4)}`;
    return `$${(cost / 1000000).toFixed(2)}`;
  }

  function scheduleTailFlush() {
    if (rafScheduled) return;
    rafScheduled = true;
    requestAnimationFrame(() => {
      rafScheduled = false;
      if (!pendingTextDelta && !pendingReasoningDelta) return;
      let streamCard = document.querySelector('[data-streaming="true"]');
      const tl = $("hx-timeline");
      if (!streamCard && tl) {
        streamCard = document.createElement("article");
        streamCard.className = "sf";
        streamCard.dataset.streaming = "true";
        streamCard.innerHTML = '<header><span class="b pt">Assistant</span> <span class="mut">· provisional</span></header><div class="mut" data-role="reasoning"></div><div data-role="body"></div>';
        tl.appendChild(streamCard);
      }
      if (streamCard) {
        if (pendingReasoningDelta) {
          const r = streamCard.querySelector('[data-role="reasoning"]');
          if (r) r.textContent += pendingReasoningDelta;
          pendingReasoningDelta = "";
        }
        if (pendingTextDelta) {
          const b = streamCard.querySelector('[data-role="body"]');
          if (b) b.textContent += pendingTextDelta;
          pendingTextDelta = "";
        }
        if (tl) tl.scrollTop = tl.scrollHeight;
      }
    });
  }

  async function sendRawEnvelope(envelope) {
    const res = await fetch("/api/v1/submit", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(envelope)
    });
    return res.json();
  }

  async function submitPayload(kindObj) {
    const envelope = { request_id: String(nextReqId++), work_item_id: workItemId, kind: kindObj };
    const pk = pocket();
    if (typeof navigator !== "undefined" && navigator.onLine === false && pk) {
      pk.enqueueOffline(envelope);
      return { ok: true, queued_offline: true };
    }
    try {
      const resp = await sendRawEnvelope(envelope);
      if (resp && resp.ok === false && resp.error) {
        const msg = resp.error.detail ? `${resp.error.code}: ${resp.error.detail}` : (resp.error.code || "Rejected");
        appendCard(`<section class="sf"><span class="b">Gateway</span> <span class="warn-txt">· ${escapeHtml(msg)}</span></section>`);
      }
      return resp;
    } catch (err) {
      if (pk) pk.enqueueOffline(envelope);
      return { ok: false, error: String(err) };
    }
  }

  function appendCard(html) {
    const tl = $("hx-timeline");
    if (!tl) return;
    const wrap = document.createElement("div");
    wrap.innerHTML = html;
    if (wrap.firstElementChild) tl.appendChild(wrap.firstElementChild);
    tl.scrollTop = tl.scrollHeight;
  }

  function buildApprovalCardHtml(evSeq, turnId, reasonSummary, ap) {
    const pk = pocket();
    const d = (ap && ap.digest) || "";
    const toolName = (ap && ap.tool_name) || "";
    const scope = pk ? pk.classifyToolScope(toolName) : null;
    const deckHtml = pk ? pk.buildHunkDeckHtml(turnId, ap) : "";
    const fallbackPre = (!deckHtml && ap)
      ? `<pre class="mut">${escapeHtml([ap.target_path ? "path: " + ap.target_path : "", ap.command_preview ? "cmd: " + ap.command_preview : "", ap.unified_diff || ""].filter(Boolean).join("\n"))}</pre>`
      : "";
    const sessDis = scope ? "" : " disabled aria-disabled=\"true\"";
    return `<section class="sf approval-card" data-park-turn="${turnId}" data-park-seq="${evSeq}"><div class="b pt">Approval required</div><div>${escapeHtml(reasonSummary)}</div>${deckHtml || fallbackPre}<div class="mut">${d ? "SHA-256 " + escapeHtml(d.slice(0, 12)) + "…" : "Execution paused pending confirmation."}</div><div style="display:flex;gap:8px;margin-top:10px;flex-wrap:wrap"><button type="button" class="btn btn-pri" data-approve="${turnId}" data-seq="${evSeq}" data-digest="${escapeHtml(d)}">Approve ✓</button><button type="button" class="btn" data-approve-session="${turnId}" data-seq="${evSeq}" data-scope="${escapeHtml(scope || "")}" data-digest="${escapeHtml(d)}"${sessDis}>Allow Session</button><button type="button" class="btn" data-reject="${turnId}" data-seq="${evSeq}">Reject ✕</button><button type="button" class="btn" data-review="${turnId}">Review</button></div></section>`;
  }

  function parseSlashControl(raw) {
    const trimmed = raw.trim();
    if (!trimmed.startsWith("/")) return null;
    const parts = trimmed.split(/\s+/), head = parts[0], arg1 = parts[1];
    if (head === "/mode") {
      if (!arg1) return { localNotice: `Active mode: ${activeMode} (options: chat, research, engineer)` };
      const m = arg1.toLowerCase();
      if (!["chat", "research", "engineer"].includes(m)) return { localError: `Unknown mode '${arg1}'` };
      activeMode = m;
      return { localNotice: `Mode set to ${m}` };
    }
    if (head === "/session") {
      const sub = arg1 || "list", name = parts[2];
      if (sub === "new") return { command: { op: "session_new", name: name || `session-${nextSessionIdx++}` } };
      if ((sub === "switch" || sub === "resume") && name) return { command: { op: "session_switch", name } };
      if (sub === "switch" || sub === "resume") return { localError: "Usage: /session switch <name>" };
      if (sub === "fork") return { command: { op: "session_fork", name: name || `fork-${nextSessionIdx++}` } };
      return null;
    }
    if (head === "/compact") {
      const parsed = arg1 !== undefined ? Number.parseInt(arg1, 10) : 45;
      return { command: { op: "compact_zone2", target_pct: Number.isFinite(parsed) ? Math.min(100, Math.max(1, parsed)) : 45 } };
    }
    if (head === "/model") return arg1 ? { command: { op: "switch_model", model_id: arg1 } } : { localError: "Usage: /model <model_id>" };
    if (head === "/posture" && arg1) return { command: { op: "set_posture", posture: arg1, confirmed_nobars: ["confirm", "--confirm", "yes"].includes((parts[2] || "").toLowerCase()) } };
    if (head === "/phase" && arg1) return { command: { op: "set_phase", phase: arg1 } };
    if (head === "/pin" && arg1) {
      return ((arg1 === "fact" || arg1 === "file") && parts.length > 2)
        ? { command: { op: "pin_fact", pin_kind: arg1, value: parts.slice(2).join(" ") } }
        : { command: { op: "pin_fact", pin_kind: "fact", value: parts.slice(1).join(" ") } };
    }
    if ((head === "/reasoning" || head === "/effort") && arg1) return { command: { op: "set_reasoning", effort: arg1 } };
    if (head === "/undo") return { command: { op: "undo_turn" } };
    return null;
  }

  async function resyncTimelineFromSnapshot(keepApproval = false) {
    const res = await fetch(`/api/v1/snapshot?work_item_id=${encodeURIComponent(workItemId)}`);
    if (!res.ok) return;
    const snap = await res.json(), tl = $("hx-timeline");
    if (!tl || !Array.isArray(snap.visible_records)) return;
    const preservedApproval = keepApproval && snap.turn_status === "parked" ? tl.querySelector(".approval-card") : null;
    pendingTextDelta = ""; pendingReasoningDelta = ""; tl.innerHTML = "";
    turnStatus = snap.turn_status || "idle";
    if (typeof snap.snapshot_seq === "number") lastSeq = Math.max(lastSeq, snap.snapshot_seq);
    let maxTurnId = 0;
    for (const rec of snap.visible_records) {
      if (typeof rec.turn_id === "number" && rec.turn_id > maxTurnId) maxTurnId = rec.turn_id;
      if (rec.kind === "user_message") appendCard(`<article class="sf"><span class="b">You</span><div>${escapeHtml(rec.content || "")}</div></article>`);
      else if (rec.kind === "assistant_message") {
        const r = rec.reasoning_content ? `<div class="mut">${escapeHtml(rec.reasoning_content)}</div>` : "";
        appendCard(`<article class="sf"><header><span class="b pt">Assistant</span></header>${r}<div>${escapeHtml(rec.visible_text || "")}</div></article>`);
      } else if (rec.kind === "tool_call_settled") {
        appendCard(`<section class="sf"><span class="b">Tool #${rec.tool_call_id}</span> <span class="${rec.is_error ? "warn-txt" : "mut"}">· ${escapeHtml(rec.inline_preview || "")}</span></section>`);
      } else if (rec.kind === "compaction_summary") {
        appendCard(`<section class="sf"><span class="b">Zone-2 Compacted</span> <span class="mut">· ${escapeHtml(rec.summary_text || "")}</span></section>`);
      }
    }
    if (snap.in_flight && (snap.in_flight.text || snap.in_flight.reasoning)) {
      const inf = snap.in_flight;
      maxTurnId = Math.max(maxTurnId, Number(inf.turn_id || 0));
      appendCard(`<article class="sf" data-streaming="true"><header><span class="b pt">Assistant</span> <span class="mut">· provisional</span></header><div class="mut" data-role="reasoning">${escapeHtml(inf.reasoning || "")}</div><div data-role="body">${escapeHtml(inf.text || "")}</div></article>`);
    }
    if (turnStatus === "parked") {
      if (snap.parked) {
        activeTurnId = Number(snap.parked.turn_id || maxTurnId || 1);
        appendCard(buildApprovalCardHtml(snap.parked.seq, activeTurnId, snap.parked.reason_summary || "Approval required", snap.parked.approval || null));
      } else if (preservedApproval) {
        tl.appendChild(preservedApproval);
        activeTurnId = Number(preservedApproval.dataset.parkTurn || maxTurnId || 1);
      }
    } else {
      activeTurnId = turnStatus === "active" ? maxTurnId : 0;
    }
    const badge = $("hx-run-status");
    if (badge) badge.textContent = turnStatus === "parked" ? "Approval" : turnStatus === "active" ? "Running" : "Idle";
  }

  function enqueueSnapshotResync(keepApproval = false) {
    resyncChain = resyncChain.then(() => resyncTimelineFromSnapshot(keepApproval)).catch(() => {});
    return resyncChain;
  }

  function applySurfaceEventImmediate(ev) {
    lastEventAt = Date.now();
    lastSeq = Math.max(lastSeq, Number(ev.seq || 0));
    const conn = $("hx-conn-pill");
    if (conn) { conn.textContent = "● Connected"; conn.className = "pill ok-txt b"; }

    if (ev.type === "turn_started") {
      turnStatus = "active"; activeTurnId = Number(ev.turn_id || 0);
      const badge = $("hx-run-status"); if (badge) badge.textContent = "Running";
    } else if (ev.type === "reasoning_delta") {
      pendingReasoningDelta += ev.delta || ""; scheduleTailFlush();
    } else if (ev.type === "text_delta") {
      pendingTextDelta += ev.delta || ""; scheduleTailFlush();
    } else if (ev.type === "retract") {
      enqueueSnapshotResync(true);
    } else if (ev.type === "workflow_progress") {
      const pct = ev.total_steps ? Math.round((ev.completed_steps * 100) / ev.total_steps) : 100;
      const bar = $("hx-insp-bar"); if (bar) bar.style.width = pct + "%";
      const chips = (ev.steps || []).map((s) => `<div class="step-chip ${s.state === "active" ? "is-active" : ""}">${s.state === "done" ? "✓" : s.state === "active" ? "◔" : "○"} ${escapeHtml(s.label)}</div>`).join("");
      const wfCard = document.querySelector(`[data-wf-turn="${ev.turn_id}"]`);
      const inner = `<div style="display:flex;justify-content:space-between"><span class="b">Workflow · ${escapeHtml(ev.label)}</span><span class="pill pill-accent">${pct}%</span></div><div class="bar" style="margin:8px 0 10px"><i style="width:${pct}%"></i></div><div class="stepper">${chips}</div>`;
      if (wfCard) wfCard.innerHTML = inner; else appendCard(`<section class="sf" data-wf-turn="${ev.turn_id}">${inner}</section>`);
    } else if (ev.type === "runtime_telemetry") {
      const tok = $("hx-kv-tokens"), kv = $("hx-kv-pct"), kvBar = $("hx-kv-bar"), costEl = $("hx-cost-lbl");
      if (tok) tok.textContent = `${ev.input_tokens || 0} in / ${ev.output_tokens || 0} out · ${ev.tokens_per_sec || 0}/s`;
      const z2Ctx = typeof ev.zone2_ctx_pct === "number" ? ` · Ctx ${ev.zone2_ctx_pct}%` : "";
      if (kv) kv.textContent = `${ev.kv_total_pct}% (${ev.cached_tokens || 0} hit · Z1 ${ev.kv_z1_pct}% · Z2 ${ev.kv_z2_pct}% · Z3 ${ev.kv_z3_pct}%${z2Ctx})`;
      if (kvBar) kvBar.style.width = `${ev.kv_total_pct}%`;
      if (costEl) costEl.textContent = formatCostUusd(ev.turn_cost_uusd);
    } else if (ev.type === "evidence_published") {
      appendCard(`<section class="sf" style="display:flex;justify-content:space-between;align-items:center"><div><span class="b">Evidence</span> · ${escapeHtml(ev.title)} <span class="mut">· ${escapeHtml(ev.summary)}</span></div><button type="button" class="btn" data-review="${ev.turn_id || 1}">View</button></section>`);
    } else if (ev.type === "turn_parked") {
      turnStatus = "parked"; activeTurnId = Number(ev.turn_id || activeTurnId || 0);
      const badge = $("hx-run-status"); if (badge) badge.textContent = "Approval";
      const existing = document.querySelector(`[data-park-turn="${ev.turn_id}"]`) || document.querySelector(".approval-card");
      if (existing) existing.remove();
      appendCard(buildApprovalCardHtml(ev.seq || 0, ev.turn_id, ev.reason_summary || "Approval required", ev.approval || null));
    } else if (ev.type === "soft_interrupt") {
      const who = ev.client_id ? ` (${escapeHtml(ev.client_id)})` : "";
      appendCard(`<section class="sf"><span class="b">Soft Interrupt${who}</span> <span class="mut">· ${escapeHtml(ev.note || "")}</span></section>`);
    } else if (ev.type === "control_applied") {
      if (ev.active_work_item_id) workItemId = String(ev.active_work_item_id);
      const tone = ev.ok === false ? "warn-txt" : "mut", op = ev.command && ev.command.op;
      const isSwitch = op === "session_new" || op === "session_switch" || op === "session_fork";
      const card = `<section class="sf"><span class="b">Control</span> <span class="${tone}">· ${escapeHtml(ev.summary || "")}</span></section>`;
      if (ev.ok !== false && (isSwitch || op === "undo_turn")) enqueueSnapshotResync(!isSwitch).then(() => appendCard(card));
      else appendCard(card);
    } else if (ev.type === "turn_stopped") {
      turnStatus = "interrupted";
      const badge = $("hx-run-status"); if (badge) badge.textContent = "Stopped";
    } else if (ev.type === "turn_done") {
      turnStatus = ev.status || "sealed"; activeTurnId = 0;
      const s = document.querySelector('[data-streaming="true"]'); if (s) s.removeAttribute("data-streaming");
      const p = document.querySelector(`[data-park-turn="${ev.turn_id}"]`); if (p) p.remove();
      const badge = $("hx-run-status"); if (badge) badge.textContent = turnStatus === "interrupted" ? "Stopped" : "Idle";
    }
  }

  function handleSurfaceEvent(ev) {
    resyncChain = resyncChain.then(() => applySurfaceEventImmediate(ev)).catch(() => {});
  }

  function connectSse() {
    if (activeEs) { try { activeEs.close(); } catch (_) {} }
    const es = new EventSource(`/api/v1/events?work_item_id=${encodeURIComponent(workItemId)}&since_seq=${lastSeq}`);
    activeEs = es;
    es.addEventListener("surface", (msg) => { try { handleSurfaceEvent(JSON.parse(msg.data)); } catch (_) {} });
    es.addEventListener("wakeup", (msg) => {
      try {
        const w = JSON.parse(msg.data);
        if (navigator.vibrate) navigator.vibrate(40);
        if ("Notification" in window && Notification.permission === "granted") new Notification("Milieu Approval Parked", { body: w.reason || "Approval required" });
      } catch (_) {}
    });
    es.addEventListener("resync", () => { enqueueSnapshotResync(true); });
    es.onerror = () => {
      es.close();
      const age = Math.max(1, Math.round((Date.now() - lastEventAt) / 1000)), conn = $("hx-conn-pill");
      if (conn) { conn.textContent = `Stale (${age}s) · Retry`; conn.className = "pill warn-txt"; }
      setTimeout(connectSse, 1500);
    };
  }

  window.addEventListener("online", () => { const pk = pocket(); if (pk) pk.flushOutbox(sendRawEnvelope); connectSse(); });
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState === "visible") { const pk = pocket(); if (pk) pk.flushOutbox(sendRawEnvelope); }
  });

  document.addEventListener("click", async (e) => {
    const t = e.target.closest("button");
    if (!t) return;
    const pk = pocket();
    if (t.dataset.lane) {
      activeLane = t.dataset.lane;
      document.querySelectorAll("[data-lane]").forEach((b) => b.classList.toggle("is-selected", b.dataset.lane === activeLane));
    } else if (t.dataset.sheetOpen && pk) {
      pk.openSheet(t.dataset.sheetOpen, (k) => submitPayload(k));
    } else if (t.id === "hx-send-btn") {
      const inp = $("hx-composer-input");
      if (!inp || !inp.value.trim()) return;
      const rawText = inp.value.trim(); inp.value = "";
      const ctrl = parseSlashControl(rawText);
      if (ctrl && ctrl.localNotice) { appendCard(`<section class="sf"><span class="b">Mode</span> <span class="mut">· ${escapeHtml(ctrl.localNotice)}</span></section>`); return; }
      if (ctrl && ctrl.localError) { appendCard(`<section class="sf"><span class="b">Control</span> <span class="warn-txt">· ${escapeHtml(ctrl.localError)}</span></section>`); return; }
      if (ctrl && ctrl.command) { await submitPayload({ type: "control", command: ctrl.command }); return; }
      const text = (pk ? pk.consumeAnchorPrefix() : "") + rawText;
      appendCard(`<article class="sf"><span class="b">You</span> <span class="mut">· just now</span><div>${escapeHtml(text)}</div></article>`);
      const busy = turnStatus === "active" || turnStatus === "parked";
      if (busy && activeLane === "followup") await submitPayload({ type: "followup", text });
      else if (busy) await submitPayload({ type: "steer", text });
      else await submitPayload({ type: "new_turn", text, workflow: activeWorkflow });
    } else if (t.id === "hx-stop-btn") {
      if (activeTurnId > 0) await submitPayload({ type: "abort_turn", turn_id: activeTurnId });
    } else if (t.dataset.approve) {
      const orig = t.textContent; t.disabled = true; t.textContent = "Applying…";
      const res = await submitPayload({ type: "resolve_park", turn_id: Number(t.dataset.approve), expected_seq: Number(t.dataset.seq || 0), approved: true, approved_digest: t.dataset.digest || "", scope: "once" });
      if (!res || res.ok === false) { t.disabled = false; t.textContent = orig; enqueueSnapshotResync(false); }
    } else if (t.dataset.approveSession) {
      const sc = t.dataset.scope;
      if (!sc) return;
      const orig = t.textContent; t.disabled = true; t.textContent = "Applying…";
      const res = await submitPayload({ type: "resolve_park", turn_id: Number(t.dataset.approveSession), expected_seq: Number(t.dataset.seq || 0), approved: true, approved_digest: t.dataset.digest || "", scope: sc });
      if (!res || res.ok === false) { t.disabled = false; t.textContent = orig; enqueueSnapshotResync(false); }
    } else if (t.dataset.reject) {
      t.disabled = true;
      const res = await submitPayload({ type: "resolve_park", turn_id: Number(t.dataset.reject), expected_seq: Number(t.dataset.seq || 0), approved: false });
      if (!res || res.ok === false) { t.disabled = false; enqueueSnapshotResync(false); }
    } else if (t.dataset.review || t.dataset.mobileNav === "system") {
      const insp = $("hx-inspector"); if (insp) insp.classList.toggle("is-sheet-open");
    } else if (t.dataset.mobileNav === "chat") {
      const insp = $("hx-inspector"); if (insp) insp.classList.remove("is-sheet-open");
      if (pk) pk.closeSheet();
    } else if ((t.dataset.mobileNav === "runs" || t.dataset.mobileNav === "settings") && pk) {
      pk.openSheet("controls", (k) => submitPayload(k));
    } else if (t.dataset.themeToggle) {
      const root = document.documentElement; root.dataset.theme = root.dataset.theme === "dark" ? "light" : "dark";
    } else if (t.dataset.motionToggle) {
      const root = document.documentElement; root.dataset.reducedMotion = root.dataset.reducedMotion === "true" ? "false" : "true";
    } else if (t.dataset.scaleStep) {
      const cur = Number(document.documentElement.style.getPropertyValue("--hx-scale") || "1");
      document.documentElement.style.setProperty("--hx-scale", String(cur >= 1.5 ? 1.0 : Number((cur + 0.15).toFixed(2))));
    }
  });

  const wfSel = $("hx-workflow-select");
  setInterval(() => { document.documentElement.dataset.turnStatus = turnStatus; }, 300);
  if (wfSel) wfSel.addEventListener("change", () => { activeWorkflow = wfSel.value; });
  document.addEventListener("click", (e) => {
    const card = e.target.closest && e.target.closest("[data-wf-pick]");
    if (!card) return;
    activeWorkflow = card.dataset.wfPick;
    if (wfSel) wfSel.value = activeWorkflow;
    document.querySelectorAll("[data-wf-pick]").forEach((c) => c.classList.toggle("is-picked", c === card));
  });
  const inp = $("hx-composer-input");
  if (inp) {
    inp.addEventListener("input", () => { const pk = pocket(); if (pk && inp.value.endsWith("@")) pk.openSheet("files", (k) => submitPayload(k)); });
    inp.addEventListener("keydown", (e) => {
      const isTouchMobile = window.matchMedia && window.matchMedia("(max-width: 900px), (pointer: coarse)").matches;
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey || (!isTouchMobile && !e.shiftKey))) {
        e.preventDefault(); const btn = $("hx-send-btn"); if (btn) btn.click();
      }
    });
  }
  if ("serviceWorker" in navigator) navigator.serviceWorker.register("/sw.js").catch(() => {});
  if (document.getElementById("hx-timeline")) connectSse();
})();
