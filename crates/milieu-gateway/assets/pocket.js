(() => {
  const OUTBOX_KEY = "milieu_pocket_outbox";
  let steerAnchor = "";
  let wsFiles = [];
  try {
    const el = document.getElementById("hx-ws-files");
    if (el && el.textContent) wsFiles = JSON.parse(el.textContent);
  } catch (_) {}

  const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

  function classifyToolScope(toolName) {
    if (toolName === "web_verify_fact" || toolName === "web_fetch_external") return "session_net";
    if (
      toolName === "patch_apply" || toolName === "edit_file" || toolName === "write_file" ||
      toolName === "exec_command" || toolName === "profile_probe" || toolName === "shell_exec"
    ) return "session_writes";
    return null;
  }

  function readOutbox() {
    try { return JSON.parse(localStorage.getItem(OUTBOX_KEY) || "[]"); } catch (_) { return []; }
  }
  function writeOutbox(items) {
    try { localStorage.setItem(OUTBOX_KEY, JSON.stringify(items.slice(-32))); } catch (_) {}
    const pill = document.getElementById("hx-outbox-pill");
    if (pill) {
      pill.hidden = items.length === 0;
      pill.textContent = items.length ? `Outbox (${items.length})` : "";
    }
  }

  function parseUnifiedHunks(rawDiff, fallbackPath) {
    const hunks = [];
    let curFile = (fallbackPath || "workspace").replace(/^[ab]\//, "");
    let oLn = 1, nLn = 1;
    for (const raw of String(rawDiff || "").split(/\r?\n/)) {
      if (raw.startsWith("+++ ")) {
        const p = raw.slice(4).split("\t")[0].trim().replace(/^[ab]\//, "");
        if (p && p !== "/dev/null") curFile = p;
        continue;
      }
      if (raw.startsWith("--- ") || raw.startsWith("diff --git") || raw.startsWith("index ")) continue;
      if (raw.startsWith("@@")) {
        const m = raw.match(/-(\d+)(?:,\d+)?\s+\+(\d+)/);
        oLn = m ? Math.max(1, Number(m[1])) : 1;
        nLn = m ? Math.max(1, Number(m[2])) : 1;
        hunks.push({ file: curFile, header: raw, add: 0, del: 0, lines: [] });
        continue;
      }
      if (!hunks.length && (raw.startsWith("+") || raw.startsWith("-"))) {
        hunks.push({ file: curFile, header: "@@ -1 +1 @@", add: 0, del: 0, lines: [] });
      }
      const h = hunks[hunks.length - 1];
      if (!h) continue;
      if (raw.startsWith("+")) {
        h.add++; h.lines.push({ k: "is-add", s: "+", o: "", n: nLn, a: nLn, c: raw.slice(1) }); nLn++;
      } else if (raw.startsWith("-")) {
        h.del++; h.lines.push({ k: "is-del", s: "-", o: oLn, n: "", a: oLn, c: raw.slice(1) }); oLn++;
      } else if (raw.length) {
        h.lines.push({ k: "", s: " ", o: oLn, n: nLn, a: nLn, c: raw.startsWith(" ") ? raw.slice(1) : raw });
        oLn++; nLn++;
      }
    }
    return hunks.filter((h) => h.lines.length > 0);
  }

  function buildHunkDeckHtml(turnId, ap) {
    if (!ap || !ap.unified_diff) return "";
    const hunks = parseUnifiedHunks(ap.unified_diff, ap.target_path);
    if (!hunks.length) return "";
    const panels = hunks.map((h, i) => {
      const rows = h.lines.map((ln) =>
        `<tr class="hx-diff-row ${ln.k}" data-steer-anchor="@${esc(h.file)}:L${ln.a}"><td class="hx-diff-ln">${ln.o}</td><td class="hx-diff-ln">${ln.n}</td><td class="hx-diff-sig">${ln.s}</td><td class="hx-diff-code">${esc(ln.c)}</td></tr>`
      ).join("");
      return `<div class="hx-hunk-panel" data-hunk-slide="${i}"${i > 0 ? " hidden" : ""}><div class="hx-hunk-hdr"><span class="b">${esc(h.file)}</span><span class="mut">Hunk ${i + 1}/${hunks.length} · +${h.add} -${h.del}</span></div><div class="hx-diff-scroll"><table class="hx-diff-tbl"><tbody>${rows}</tbody></table></div></div>`;
    }).join("");
    const nav = hunks.length > 1
      ? `<div class="hx-hunk-nav"><button type="button" class="btn" data-hunk-prev="1">← Prev</button><span class="mut" data-hunk-counter="1">1 / ${hunks.length}</span><button type="button" class="btn" data-hunk-next="1">Next →</button></div>`
      : "";
    return `<div class="hx-hunk-deck" data-hunk-deck="${turnId}" data-hunk-count="${hunks.length}" data-hunk-idx="0"><div class="hx-hunk-top"><span class="b pt">Swipeable Hunk Deck</span><span class="mut">Tap line to steer</span></div>${panels}${nav}</div>`;
  }

  function stepDeck(deck, delta) {
    if (!deck) return;
    const count = Number(deck.dataset.hunkCount || "1");
    const next = Math.max(0, Math.min(count - 1, Number(deck.dataset.hunkIdx || "0") + delta));
    deck.dataset.hunkIdx = String(next);
    deck.querySelectorAll("[data-hunk-slide]").forEach((p) => { p.hidden = Number(p.dataset.hunkSlide) !== next; });
    const ctr = deck.querySelector("[data-hunk-counter]");
    if (ctr) ctr.textContent = `${next + 1} / ${count}`;
  }

  function setSteerAnchor(anchor) {
    steerAnchor = anchor || "";
    const bar = document.getElementById("hx-steer-anchor");
    const lbl = document.getElementById("hx-steer-anchor-txt");
    if (bar && lbl) {
      bar.hidden = !steerAnchor;
      lbl.textContent = steerAnchor;
    }
  }

  function closeSheet() {
    const sheet = document.getElementById("hx-pocket-sheet");
    if (sheet && sheet.open) sheet.close();
  }

  function openSheet(mode, submitCmd) {
    const sheet = document.getElementById("hx-pocket-sheet");
    const body = document.getElementById("hx-pocket-sheet-body");
    if (!sheet || !body) return;
    if (mode === "files") {
      const renderFiles = (q) => {
        const low = q.trim().toLowerCase();
        const hits = wsFiles.filter((f) => {
          if (!low) return true;
          let qi = 0;
          const fl = f.toLowerCase();
          for (let i = 0; i < fl.length && qi < low.length; i++) if (fl[i] === low[qi]) qi++;
          return qi === low.length;
        }).slice(0, 24);
        const list = document.getElementById("hx-file-results");
        if (list) list.innerHTML = hits.map((f) =>
          `<div style="display:flex;gap:6px"><button type="button" class="btn" style="flex:1;text-align:left;overflow:hidden;text-overflow:ellipsis" data-pick-file="${esc(f)}">@${esc(f)}</button><button type="button" class="btn" data-pin-file="${esc(f)}">Pin</button></div>`
        ).join("") || `<div class="mut">No matching workspace files.</div>`;
      };
      body.innerHTML = `<div style="display:flex;justify-content:space-between;align-items:center"><h2 style="margin:0;font-size:1rem">@file Workspace Picker</h2><button type="button" class="btn" data-sheet-close="1">Done</button></div><input id="hx-file-q" type="search" autofocus placeholder="Fuzzy filter files…" class="hx-sheet-search" aria-label="Filter workspace files"><div id="hx-file-results" style="display:flex;flex-direction:column;gap:6px;max-height:46dvh;overflow-y:auto"></div>`;
      renderFiles("");
      const qInp = document.getElementById("hx-file-q");
      if (qInp) qInp.addEventListener("input", () => renderFiles(qInp.value));
    } else {
      body.innerHTML = `<div style="display:flex;justify-content:space-between;align-items:center"><h2 style="margin:0;font-size:1rem">Pocket Deck Controls</h2><button type="button" class="btn" data-sheet-close="1" autofocus>Done</button></div><div class="mut">Reasoning Strength</div><div style="display:grid;grid-template-columns:repeat(4,1fr);gap:6px">${["low","medium","high","max"].map((e) => `<button type="button" class="btn" data-quick-cmd="reasoning" data-val="${e}">${e.toUpperCase()}</button>`).join("")}</div><div class="mut">Edit Posture</div><div style="display:grid;grid-template-columns:repeat(2,1fr);gap:6px">${["read-only","ask-edits","auto-workspace","no-bars"].map((p) => `<button type="button" class="btn" data-quick-cmd="posture" data-val="${p}">${p}</button>`).join("")}</div><div style="display:grid;grid-template-columns:repeat(3,1fr);gap:6px"><button type="button" class="btn" data-quick-cmd="compact">Compact 45%</button><button type="button" class="btn" data-quick-cmd="fork">Fork Session</button><button type="button" class="btn" data-quick-cmd="undo">Undo Turn</button></div>`;
    }
    if (!sheet.open) sheet.showModal();
    body.onclick = async (ev) => {
      const b = ev.target.closest("button");
      if (!b) return;
      if (b.dataset.sheetClose) { closeSheet(); }
      else if (b.dataset.pickFile) {
        const inp = document.getElementById("hx-composer-input");
        if (inp) { inp.value = (inp.value.replace(/@$/, "") + (inp.value && !inp.value.endsWith(" ") && !inp.value.endsWith("@") ? " " : "") + "@" + b.dataset.pickFile + " "); inp.focus(); }
        closeSheet();
      } else if (b.dataset.pinFile && submitCmd) {
        closeSheet();
        await submitCmd({ type: "control", command: { op: "pin_fact", pin_kind: "file", value: b.dataset.pinFile } });
      } else if (b.dataset.quickCmd && submitCmd) {
        const c = b.dataset.quickCmd, v = b.dataset.val || "";
        closeSheet();
        if (c === "reasoning") await submitCmd({ type: "control", command: { op: "set_reasoning", effort: v } });
        else if (c === "posture") await submitCmd({ type: "control", command: { op: "set_posture", posture: v, confirmed_nobars: v === "no-bars" } });
        else if (c === "compact") await submitCmd({ type: "control", command: { op: "compact_zone2", target_pct: 45 } });
        else if (c === "fork") await submitCmd({ type: "control", command: { op: "session_fork", name: `fork-${Date.now() % 1000}` } });
        else if (c === "undo") await submitCmd({ type: "control", command: { op: "undo_turn" } });
      }
    };
  }

  let touchStartX = 0, touchStartY = 0, activeDeck = null;
  document.addEventListener("pointerdown", (e) => {
    const d = e.target.closest("[data-hunk-deck]");
    if (d) { activeDeck = d; touchStartX = e.clientX; touchStartY = e.clientY; }
  });
  document.addEventListener("pointerup", (e) => {
    if (!activeDeck) return;
    const dx = e.clientX - touchStartX, dy = e.clientY - touchStartY;
    const deck = activeDeck;
    activeDeck = null;
    if (Math.abs(dx) > 52 && Math.abs(dx) > Math.abs(dy) * 1.4) stepDeck(deck, dx < 0 ? 1 : -1);
  });
  document.addEventListener("click", (e) => {
    const row = e.target.closest("[data-steer-anchor]");
    if (row) {
      setSteerAnchor(row.dataset.steerAnchor);
      const inp = document.getElementById("hx-composer-input");
      if (inp) inp.focus();
      return;
    }
    if (e.target.closest("[data-hunk-prev]")) stepDeck(e.target.closest("[data-hunk-deck]"), -1);
    else if (e.target.closest("[data-hunk-next]")) stepDeck(e.target.closest("[data-hunk-deck]"), 1);
    else if (e.target.closest("[data-clear-anchor]")) setSteerAnchor("");
  });

  writeOutbox(readOutbox());
  window.__HX_POCKET__ = {
    buildHunkDeckHtml, classifyToolScope, openSheet, closeSheet,
    consumeAnchorPrefix: () => { const p = steerAnchor ? `[${steerAnchor}] ` : ""; setSteerAnchor(""); return p; },
    enqueueOffline: (body) => { const q = readOutbox(); q.push(body); writeOutbox(q); },
    flushOutbox: async (sendRaw) => {
      const q = readOutbox();
      if (!q.length) return;
      const rem = [];
      for (const item of q) {
        try { await sendRaw(item); } catch (_) { rem.push(item); }
      }
      writeOutbox(rem);
    }
  };
})();
