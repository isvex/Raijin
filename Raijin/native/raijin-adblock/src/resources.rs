//! Redirect stand-ins: when a list rule says `$redirect=<name>`, the blocked request is answered with a tiny harmless resource of the right
//! type (a blank script, a 1x1 image, a silent clip, an ad-player stub...) instead of failing, so players and pages that wait for the
//! request keep going. The bytes are uBlock Origin's redirect resources (GPL-3.0-or-later, see resources/NOTICE.txt), embedded at compile time:
//! no network, no executable code is ever fetched, and they are only ever sent back as the response to the blocked request.
use adblock::resources::{MimeType, Resource, ResourceType};

struct Entry { name: &'static str, kind: MimeType, aliases: &'static [&'static str], bytes: &'static [u8] }
macro_rules! res { ($name:literal, $kind:ident, [$($alias:literal),*]) => { Entry { name: $name, kind: MimeType::$kind, aliases: &[$($alias),*], bytes: include_bytes!(concat!("../resources/", $name)) } }; }

// Names and aliases as the uBO redirect-resource table defines them (the names the public lists use).
static TABLE: &[Entry] = &[
    res!("1x1.gif", ImageGif, ["1x1-transparent.gif"]),
    res!("2x2.png", ImagePng, ["2x2-transparent.png"]),
    res!("3x2.png", ImagePng, ["3x2-transparent.png"]),
    res!("32x32.png", ImagePng, ["32x32-transparent.png"]),
    res!("adthrive_abd.js", ApplicationJavascript, []),
    res!("amazon_ads.js", ApplicationJavascript, ["amazon-adsystem.com/aax2/amzn_ads.js"]),
    res!("amazon_apstag.js", ApplicationJavascript, ["amazon-adsystem.com/aax2/apstag.js"]),
    res!("chartbeat.js", ApplicationJavascript, ["static.chartbeat.com/chartbeat.js"]),
    res!("doubleclick_instream_ad_status.js", ApplicationJavascript, ["doubleclick.net/instream/ad_status.js"]),
    res!("empty", TextPlain, []),
    res!("fingerprint2.js", ApplicationJavascript, []),
    res!("fingerprint3.js", ApplicationJavascript, []),
    res!("google-analytics_analytics.js", ApplicationJavascript, ["google-analytics.com/analytics.js", "googletagmanager_gtm.js", "googletagmanager.com/gtm.js"]),
    res!("google-analytics_cx_api.js", ApplicationJavascript, ["google-analytics.com/cx/api.js"]),
    res!("google-analytics_ga.js", ApplicationJavascript, ["google-analytics.com/ga.js"]),
    res!("google-ima.js", ApplicationJavascript, ["google-ima3"]),
    res!("googlesyndication_adsbygoogle.js", ApplicationJavascript, ["googlesyndication.com/adsbygoogle.js"]),
    res!("googletagservices_gpt.js", ApplicationJavascript, ["googletagservices.com/gpt.js"]),
    res!("hd-main.js", ApplicationJavascript, []),
    res!("nitropay_ads.js", ApplicationJavascript, []),
    res!("nobab2.js", ApplicationJavascript, []),
    res!("nofab.js", ApplicationJavascript, ["fuckadblock.js-3.2.0"]),
    res!("noop-0.1s.mp3", AudioMp3, ["noopmp3-0.1s", "abp-resource:blank-mp3"]),
    res!("noop-1s.mp4", VideoMp4, ["noopmp4-1s", "abp-resource:blank-mp4"]),
    res!("noop-vast2.xml", TextXml, ["noopvast-2.0"]),
    res!("noop-vast3.xml", TextXml, ["noopvast-3.0"]),
    res!("noop-vmap1.xml", TextXml, ["noop-vmap1.0.xml", "noopvmap-1.0"]),
    res!("noop.css", TextCss, ["noopcss"]),
    res!("noop.html", TextHtml, ["noopframe"]),
    res!("noop.js", ApplicationJavascript, ["noopjs", "abp-resource:blank-js"]),
    res!("noop.json", ApplicationJson, ["noopjson"]),
    res!("noop.txt", TextPlain, ["nooptext"]),
    res!("outbrain-widget.js", ApplicationJavascript, ["widgets.outbrain.com/outbrain.js"]),
    res!("popads.js", ApplicationJavascript, ["popads.net.js", "prevent-popads-net.js"]),
    res!("prebid-ads.js", ApplicationJavascript, []),
    res!("scorecardresearch_beacon.js", ApplicationJavascript, ["scorecardresearch.com/beacon.js"]),
    res!("sensors-analytics.js", ApplicationJavascript, []),
];

pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(A[(n >> 18 & 63) as usize] as char); out.push(A[(n >> 12 & 63) as usize] as char);
        out.push(if c.len() > 1 { A[(n >> 6 & 63) as usize] as char } else { '=' }); out.push(if c.len() > 2 { A[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub fn all() -> Vec<Resource> {
    TABLE.iter().map(|e| Resource {
        name: e.name.to_string(), aliases: e.aliases.iter().map(|a| a.to_string()).collect(), kind: ResourceType::Mime(e.kind.clone()),
        content: base64(e.bytes), dependencies: vec![], permission: Default::default(),
    }).collect()
}

#[cfg(test)] mod tests {
    #[test] fn base64_matches_known_vectors() {
        assert_eq!(super::base64(b""), ""); assert_eq!(super::base64(b"f"), "Zg=="); assert_eq!(super::base64(b"fo"), "Zm8="); assert_eq!(super::base64(b"foo"), "Zm9v"); assert_eq!(super::base64(b"foob"), "Zm9vYg==");
    }
    #[test] fn every_resource_is_small_and_named_once() {
        let all = super::all(); let total: usize = super::TABLE.iter().map(|e| e.bytes.len()).sum();
        assert!(total < 70_000, "embedded bytes {total}");
        let mut names = std::collections::HashSet::new();
        for r in &all { assert!(names.insert(r.name.clone()), "{}", r.name); for a in &r.aliases { assert!(names.insert(a.clone()), "{a}"); } }
    }
}
