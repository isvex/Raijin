# Parts made by others

| Part | Where | License |
|---|---|---|
| uBlock Origin scriptlets and procedural filter engine, by Raymond Hill and contributors | `Raijin/native/raijin-shell/assets/scriptlet-library.txt`, `procedural-engine.js` | GPL-3.0-or-later |
| uBlock Origin redirect resources | `Raijin/native/raijin-adblock/resources` | GPL-3.0-or-later |
| adblock-rust, by Brave, with Raijin's changes (`CHANGES-RAIJIN.md`) | `Raijin/native/upstream/adblock` | MPL-2.0 |
| EasyList and EasyPrivacy snapshots | `Raijin/native/filter-sources` | GPL-3.0-or-later or CC BY-SA 3.0-or-later, see https://easylist.to/pages/licence.html |
| Peter Lowe's list, as shipped in uBlock Origin Lite | `Raijin/third-party/NativeFilter-pgl-source.json` | see `NativeFilter-NOTICE.txt` |
| Popular-site directory, from the Majestic Million | `Raijin/native/raijin-shell/src/popular_sites.txt` | CC BY 3.0, see `THIRD-PARTY-NOTICES.md` beside it |
| Bergamot translation loader, by Mozilla | `Raijin/native/raijin-shell/package-assets/Translation` | MPL-2.0 |
| TTV AB extension, by GosuDRM (https://github.com/GosuDRM/TTV-AB), unchanged | `Raijin/native/raijin-shell/package-assets/TTV-AB.zip` | MIT-based with attribution, see `TTV-AB-LICENSE.txt` |
| Rust libraries of the ad-block engine | fetched by Cargo; exact versions and checksums in `Cargo.lock`, licenses in `Raijin/native/dependency-licenses.json` | mostly MIT, Apache-2.0, MPL-2.0 or Unicode-3.0 |
| GCC and mingw-w64 runtime parts linked by the compiler | notices in `Raijin/third-party/UnifiedNative` | see the notices |

Not in this repository: the Microsoft Edge WebView2 Runtime, which Windows provides and updates, and `WebView2Loader.dll`
from Microsoft's WebView2 SDK (license in `Raijin/third-party/WebView2-LICENSE.txt`).

uBlock Origin's own source: https://github.com/gorhill/uBlock. These projects are not affiliated with Raijin.
