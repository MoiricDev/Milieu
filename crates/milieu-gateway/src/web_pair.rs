//! Styled pairing gate HTML (zero inline `style=`, prefetch-safe `?code=` prefill, early theme sync).

use crate::diff_deck::push_html_escaped;

/// Renders the unauthenticated pairing gate with optional prefilled code and error message.
#[must_use]
pub(crate) fn render_pair_gate_html(prefill_code: Option<&str>, error_msg: Option<&str>) -> String {
    let mut html = String::with_capacity(1900);
    html.push_str(
        "<!doctype html><html lang=\"en\" data-theme=\"dark\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover\">\
<meta name=\"theme-color\" content=\"#0F1012\">\
<script src=\"/theme.js?v=18\"></script>\
<link rel=\"manifest\" href=\"/manifest.webmanifest?v=18\">\
<link rel=\"icon\" href=\"/icon.svg?v=18\" type=\"image/svg+xml\">\
<link rel=\"stylesheet\" href=\"/tokens.css?v=18\">\
<link rel=\"stylesheet\" href=\"/app.css?v=18\">\
<title>Milieu · Pair Device</title></head>\
<body class=\"pair-body\"><main class=\"pair-gate\">\
<div class=\"pair-brand\"><span class=\"led led-warn\"></span><span class=\"pair-title\">Milieu</span><span class=\"meta mono\">Pair device</span></div>\
<p class=\"pair-desc\">This device session is not paired. Run <code>milieu pair</code> on the host workstation and enter the 8-character code below.</p>",
    );
    if let Some(err) = error_msg {
        html.push_str("<div class=\"banner banner-err\" role=\"alert\">");
        push_html_escaped(&mut html, err);
        html.push_str("</div>");
    }
    html.push_str("<form method=\"post\" action=\"/pair\" class=\"pair-form\">");
    html.push_str("<input name=\"code\" type=\"text\" inputmode=\"text\" autocomplete=\"one-time-code\" autocapitalize=\"characters\" spellcheck=\"false\" placeholder=\"ABCD-EFGH\" required class=\"input pair-input\" value=\"");
    if let Some(code) = prefill_code {
        let clean: String = code
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(16)
            .collect();
        push_html_escaped(&mut html, &clean);
    }
    html.push_str("\"><button type=\"submit\" class=\"btn btn-accent\">Pair</button></form>");
    html.push_str(
        "<div class=\"pair-meta meta mono\">Single-use 120s code · SameSite=Lax HttpOnly session</div>\
</main></body></html>",
    );
    html
}
