# Raijin modifications to adblock-rust 0.14.0

Upstream: Brave adblock-rust, tag v0.14.0, revision c69c8156e8eaa3bdf66545127e3c1915fe7dd7a9 (2026-12-22, ADR 0103;
updated from 0.13.11 at 48ef8d938f3ca41c9387f6661bfa122bba10bd77, from 0.13.7 at
fe960fbf5485b9f266e5a7f64973aadbd430c60c on 2026-12-21, from 0.13.6 at
1108c61472dd5a29ae56388ee936048c4fe5a69f on 2026-12-16; 0.13.3 before 2026-12-08, ADR 0089).
Covered source remains available under MPL-2.0; see LICENSE and each file's notices.
The release asset of Raijin's modifications contains this crate, not Raijin's private
application source or signing material.

Changes that remain local:
- src/filters/abstract_network.rs, src/filters/mod.rs, src/blocker.rs: `$removeparam`
  accepts uBlock Origin's `/regex/[i]` form (plus the `^((?!A).)*$` "does not contain"
  form), and a listed name is removed whatever its value, empty or absent, as in uBO.
- src/blocker.rs: compile each distinct `$removeparam` regex when the blocker loads its
  filter data and reuse it for request matching. The serialized rules are unchanged.
- src/filters/fb_network_builder.rs: `$to=` filters whose destinations are only public
  suffixes (`$to=com`) or only exclusions (`$to=~x`) are kept and enforced, not dropped;
  uBO's badware and scam rules depend on them (Raijin enforced them since .63).
- src/filters/network.rs: a `$to=` list that mixes public suffixes and specific domains
  keeps every destination.
- src/url_parser/mod.rs: `get_host_domain` is public so the engine DLL's site export
  reuses the one embedded resolver (ADR 0081).
- src/regex_manager.rs (2026-12-16, matching speed): the regex cache hashes its integer keys with FxHash.
- src/glob.rs (new), src/regex_manager.rs, src/lib.rs (2026-12-21, memory): `*` and `^` patterns are
  matched directly from their text; no regex is compiled or kept for them. A `/regex/` pattern is compiled
  only for a URL that contains the text all its matches need. Patterns fused into one filter compile
  separately, so one that Rust's regex cannot express (look-around) no longer disables the others.
  Verdicts are identical (106,758 recorded requests).
- src/request.rs, src/filters/network.rs, src/filters/network_matchers.rs, src/filters/abstract_network.rs
  (2026-12-22, rules that loaded but could never match; found by testing every list rule alone against an
  address written to match it): `$domain=`/`$to=` entries in uBO's entity form (`google.*`) match that name under
  any public suffix; `||host:8080/x` is the host followed by its port; `||www-shop-` (a name that goes on)
  matches any continuation; an unanchored pattern that begins with a letter or digit is no longer indexed by
  that first word, which may be the end of a longer one; `~document` is accepted; a `/regex/` without
  `match-case` keeps the case of escaped letters (`\W` is not `\w`).
- src/filters/filter_data_context.rs, src/request.rs, src/network_filter_list.rs (2026-12-22, matching speed): the
  names of a request's two sites that any rule mentions are looked up once per request and shared by all lists; only
  those are hashed for the site token maps. Names are compared as text, as in 0.14.
- src/request.rs (2026-12-22): a source that is no address (`null`, an opaque origin) counts as no source, as before
  0.14; upstream now returns an error, and Raijin could not block such a request.
- src/filters/fb_builder.rs (2026-12-22, memory): a text that was already written to the rule data is used again. 0.14
  keeps site names as text, which made the loaded rules 0.9 MB larger; with this they are 0.3 MB smaller than in 0.13.11.
- src/filters/filter_data_context.rs, src/flatbuffers/containers/flat_multimap.rs, src/network_filter_list.rs,
  src/blocker.rs (2026-12-22, matching speed): jump tables over the sorted token maps, built when the rules load.
- src/request.rs, src/filters/network_matchers.rs, src/regex_manager.rs (2026-12-22, matching speed): a pattern is
  tried only when every pair of its neighboring letters occurs in the address.
- src/cosmetic_filter_cache.rs, src/engine.rs (2026-12-22): `url_specific_resources` and `misc_generic_selectors`
  give a page's own rules and the rules every page gets apart, so the latter are prepared once.
- Cargo.toml (2026-12-22, size): `regex` without its script, age, category and segmentation tables.
- tests/unit: upstream tests that assert the upstream behavior above now assert Raijin's,
  including the serialized-format hashes of the bundled Brave list.

Changes Raijin carried that upstream now has: `$popup` (0.14.0, the same type bit and rules), one lookup of a request's
sites for all lists (0.14.0, in its own form), the moved (not copied) lowercased address in
`Request::from_detailed_parameters` (0.13.10). From 0.13.3: `$to=` matching and filter
identity (0.13.6), `%` as a token separator (0.13.4), and the hash-index growth fix (0.13.7,
replacing Raijin's own patch). New from upstream: the in-place load `Engine::deserialize_from_owner` (0.13.11; Raijin's
cache load uses it, see ADR 0100), the label check for infix hostname anchors that are not their first
occurrence (0.13.9), the infix
hostname-anchor label fix (0.13.5), same-version DAT loads without FlatBuffer
verification (0.13.4; Raijin's cache key binds the exact engine DLL, see ADR 0089).

Verified 2026-12-22: the upstream test suite passes offline with the network-only dev-dependencies (criterion,
reqwest, tokio, futures) and tests/live.rs removed: 258 + 43 tests with `css-validation`, 248 + 43 without.
