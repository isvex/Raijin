//! Eligibility for WebView2's built-in Windows app-link handoff.
use crate::{app, permissions, tab_index, webview::{Obj, call}};

/// External targets do not commit a browser document. WebView2 still decides whether
/// a scheme is registered with Windows and eligible to raise its external launch event.
pub fn is_external_target(uri: &str) -> bool {
    let Some((scheme, _)) = uri.split_once(':') else { return false; };
    let mut bytes = scheme.bytes();
    if !bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        || !bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return false;
    }
    !["http", "https", "file", "data", "blob", "about", "javascript", "filesystem",
      "chrome", "chrome-untrusted", "chrome-error", "chrome-extension", "devtools",
      "edge", "edge-untrusted", "edge-error", "edge-extension", "view-source",
      "ws", "wss", "ftp"]
        .iter().any(|internal| scheme.eq_ignore_ascii_case(internal))
}

pub enum Handoff { WebView, Fixture }

pub unsafe fn handoff(tab: u64, core: Obj, args: Obj) -> Option<Handoff> {
    unsafe {
        let a = app();
        if a.closing || a.preferences.private || core.is_null() || tab_index(tab) != Some(a.active) {
            return None;
        }
        let current = a.tabs.get(a.active)?;
        if current.core != core || current.internal || current.home || current.loading
            || current.certificate_error || current.document == 0 || current.document != current.navigation
            || a.permission.is_some() || a.http_review.is_some() || crate::popups::is_open()
        {
            return None;
        }
        let mut gesture = 0;
        if call!(args, 5, fn(*mut i32), &mut gesture) < 0 || gesture == 0 { return None; }
        let origin = permissions::web_origin(&crate::website_popups::string(args, 4)?)?;
        let fixture = crate::fault_flag("app-link-review") && crate::net::loopback_tests()
            && crate::navigation::is_loopback(&origin);
        if !fixture && (!origin.starts_with("https://") || crate::GetForegroundWindow() != a.main) {
            return None;
        }
        if permissions::web_origin(&permissions::source(core)).as_ref() != Some(&origin) {
            return None;
        }
        let uri = crate::website_popups::string(args, 3)?;
        if !is_external_target(&uri) || crate::app_links::blocked(&origin, &uri) { return None; }
        if fixture && !(crate::fault_flag("app-link-native-prompt")
            && uri == "stremio:///detail/movie/tt1234567/tt1234567")
        {
            return Some(Handoff::Fixture);
        }
        Some(Handoff::WebView)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_navigation_is_distinct_from_engine_navigation() {
        for uri in ["stremio:///detail/movie/id", "zoommtg://zoom.us/join", "mailto:user@example.test",
            "msteams://teams.microsoft.com/l/chat/example", "new+app.v1:join", "ms-settings:about"] {
            assert!(is_external_target(uri), "{uri}");
        }
        for uri in ["HTTPS://example.test/", "about:blank", "blob:https://example.test/id", "file:///C:/test",
            "data:text/plain,test", "chrome-extension://id/page", "view-source:https://example.test/",
            "javascript:void(0)", "/relative", " invalid:target", "5bad:target"] {
            assert!(!is_external_target(uri), "{uri}");
        }
    }
}
