//! Server-rendered Web Inspector `Memory` panel (`LatentMemorySnapshot` + loop-shift / JSD).

use crate::diff_deck::wfmt;

pub(crate) fn push_memory_panel_html(
    html: &mut String,
    mem: Option<&milieu_core::LatentMemorySnapshot>,
    is_home: bool,
    with_id: bool,
) {
    let id_attr = if with_id {
        " id=\"wb-memory-list\""
    } else {
        ""
    };
    wfmt(
        html,
        format_args!("<div{id_attr} class=\"kv-list\" data-memory-list=\"1\">"),
    );
    let (gdn, hola, hlpt, dedup, engram, kl_shf, c_jsd, wealth, ville_lbl, ville_cls) = match mem {
        Some(m) => (
            milieu_core::format_bytes_compact(m.gdn_state_bytes),
            m.hola_active_slots.to_string(),
            milieu_core::format_bytes_compact(m.hlpt_shared_kv_bytes),
            m.loop_dedup_pruned_tokens.to_string(),
            milieu_core::format_bps_pct(m.engram_hit_bps),
            m.loop_kl_shift_q16
                .map_or_else(|| String::from("—"), milieu_core::format_q16_metric),
            m.council_jsd_q16
                .map_or_else(|| String::from("—"), milieu_core::format_q16_metric),
            milieu_core::format_q16_factor(m.conformal_wealth_q16),
            if m.ville_alarm { "ALARM" } else { "ok" },
            if m.ville_alarm {
                "badge badge-warn mono"
            } else {
                "badge badge-ok mono"
            },
        ),
        None => (
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            String::from("—"),
            if is_home { "—" } else { "idle" },
            "badge mono",
        ),
    };
    wfmt(
        html,
        format_args!(
            "<div class=\"kv-row\"><span class=\"meta\">GDN state</span><span class=\"mono num\" data-mem-field=\"gdn\">{gdn}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">HoLA slots</span><span class=\"mono num\" data-mem-field=\"hola\">{hola}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">HLPT shared KV</span><span class=\"mono num\" data-mem-field=\"hlpt\">{hlpt}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">LoopDedup pruned</span><span class=\"mono num\" data-mem-field=\"dedup\">{dedup}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Engram hit</span><span class=\"mono num\" data-mem-field=\"engram\">{engram}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Loop KL shift</span><span class=\"mono num\" data-mem-field=\"loop_kl_shift_q16\">{kl_shf}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Council JSD</span><span class=\"mono num\" data-mem-field=\"council_jsd_q16\">{c_jsd}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Conformal wealth</span><span class=\"mono num\" data-mem-field=\"wealth\">{wealth}</span></div>\
<div class=\"kv-row\"><span class=\"meta\">Ville alarm</span><span class=\"{ville_cls}\" data-mem-field=\"ville\">{ville_lbl}</span></div>\
</div>"
        ),
    );
}
