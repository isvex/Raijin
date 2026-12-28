//! Tab strip motion: tabs glide to new places, a new tab opens in place, a dragged tab follows the pointer and settles into its slot.
//! Only drawing is animated. Clicks and hover use the real layout (`crate::strip`), except where another tab is still drawn under the pointer:
//! then that tab is meant (`pick`), so a tab that opens or moves just before a click cannot put a different tab under it.
//! A paint compares the strip with the previous paint: when the tabs, their order, pinning or spaces changed, every item that moved glides
//! from where it was drawn to its new place (160 ms, ease-out); when only the geometry changed (scrolling, resizing, sidebar width,
//! orientation), everything snaps. Off with Windows "Show animations" (crate::motion::enabled); frames run only while something moves.
use crate::Rect;
use std::collections::HashMap;

const MS: u64 = 160;
// More appearing items than this at once (session restore, expanding a big space) snap instead of animating.
const MAX_APPEARING: usize = 6;
pub const PLUS: u64 = u64::MAX;
pub fn head_key(space: u64) -> u64 { (1 << 63) | space }

#[derive(Clone, Copy, PartialEq, Debug)]
struct Track { from: Rect, to: Rect, t0: u64, grow: bool }
#[derive(Default)]
struct State { sig: Vec<u64>, vertical: Option<bool>, shown: HashMap<u64, Rect>, tracks: HashMap<u64, Track>, settle: Option<u64> }
static mut S: Option<State> = None;
fn st() -> &'static mut State { unsafe { (*(&raw mut S)).get_or_insert_with(State::default) } }

fn visible(r: &Rect) -> bool { r.right > r.left && r.bottom > r.top }
fn lerp(a: i32, b: i32, t: f32) -> i32 { (a as f32 + (b - a) as f32 * t).round() as i32 }
fn mix(a: &Rect, b: &Rect, t: f32) -> Rect { Rect { left: lerp(a.left, b.left, t), top: lerp(a.top, b.top, t), right: lerp(a.right, b.right, t), bottom: lerp(a.bottom, b.bottom, t) } }
// Where a new item starts: no width (horizontal) or no height (vertical) at its own leading edge.
fn seed(r: &Rect, vertical: bool) -> Rect { if vertical { Rect { bottom: r.top, ..*r } } else { Rect { right: r.left, ..*r } } }

/// One drawn item: where to draw it, and (while it opens) the part of it that is visible so far.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shown { pub rect: Rect, pub clip: Option<Rect> }

/// `items`: each item's key and its laid-out rect; `sig`: the strip's structure (tabs, order, pinning, spaces). `drag`: the dragged tab's key
/// and where it is drawn under the pointer. Returns what to draw, in the same order.
pub fn display(items: &[(u64, Rect)], sig: &[u64], vertical: bool, now: u64, enabled: bool, drag: Option<(u64, Rect)>) -> Vec<Shown> {
    let s = st();
    let known = s.vertical == Some(vertical);
    if !enabled || !known { s.tracks.clear(); }
    let structural = enabled && known && s.sig.as_slice() != sig;
    if structural {
        let appearing = items.iter().filter(|(k, r)| visible(r) && !s.shown.get(k).is_some_and(visible)).count();
        if appearing <= MAX_APPEARING {
            for (k, target) in items {
                if !visible(target) || drag.is_some_and(|d| d.0 == *k) { continue; }
                match s.shown.get(k) {
                    Some(p) if visible(p) => { if p != target {
                        // Another tab opened meanwhile: one already on its way to this place keeps going, and one still opening keeps opening (not squeezed).
                        let old = s.tracks.get(k).copied(); if old.is_some_and(|t| t.to == *target) { continue; }
                        s.tracks.insert(*k, Track { from: *p, to: *target, t0: now, grow: old.is_some_and(|t| t.grow) }); } }
                    _ => { s.tracks.insert(*k, Track { from: seed(target, vertical), to: *target, t0: now, grow: true }); }
                }
            }
        } else { s.tracks.clear(); }
    }
    if let Some(k) = s.settle.take() {
        if enabled && known && drag.is_none_or(|d| d.0 != k) {
            if let (Some(p), Some((_, target))) = (s.shown.get(&k).copied(), items.iter().find(|(key, _)| *key == k)) {
                if visible(&p) && visible(target) && p != *target { s.tracks.insert(k, Track { from: p, to: *target, t0: now, grow: false }); }
            }
        }
    }
    let mut out = Vec::with_capacity(items.len());
    let mut shown = HashMap::with_capacity(items.len());
    for (k, target) in items {
        let mut item = Shown { rect: *target, clip: None };
        if let Some((_, r)) = drag.filter(|d| d.0 == *k) { s.tracks.remove(k); item.rect = r; }
        else if let Some(t) = s.tracks.get(k).copied() {
            // A geometry change that is not a tab change (scroll, resize) snaps: the track no longer ends where the item is.
            let p = crate::motion::progress(t.t0, now, MS);
            if t.to != *target || !visible(target) || p >= 1.0 { s.tracks.remove(k); }
            else {
                let e = crate::motion::ease_out_cubic(p);
                if t.grow { item.clip = Some(mix(&t.from, &t.to, e)); } else { item.rect = mix(&t.from, &t.to, e); }
            }
        }
        shown.insert(*k, item.clip.unwrap_or(item.rect));
        out.push(item);
    }
    s.tracks.retain(|k, _| shown.contains_key(k));
    s.shown = shown; s.sig = sig.to_vec(); s.vertical = Some(vertical);
    out
}
/// Where an item was drawn last.
pub fn drawn(key: u64) -> Option<Rect> { unsafe { (*(&raw const S)).as_ref() }?.shown.get(&key).copied().filter(visible) }
/// The tab at a point: `laid` has the layout's rects, `shown` where each tab is drawn now, `top` the tab drawn above the others. What is
/// seen wins; where nothing is drawn yet (the next tab on its way under the pointer after a close) the layout answers, so quick closes go on.
pub fn pick(laid: &[Rect], shown: &[Option<Rect>], top: usize, x: i32, y: i32) -> Option<(usize, Rect)> {
    let inside = |r: &Rect| visible(r) && x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    let slot = laid.iter().position(inside);
    let seen = |i: usize| visible(&laid[i]) && shown.get(i).copied().flatten().is_some_and(|r| inside(&r));
    let seen = if top < laid.len() && seen(top) { Some(top) } else { (0..laid.len()).rev().find(|i| seen(*i)) };
    match seen { Some(i) if Some(i) != slot => shown[i].map(|r| (i, r)), _ => slot.map(|i| (i, laid[i])) }
}
/// A dragged tab was dropped: it glides from where it was drawn into its slot on the next paint.
pub fn settle(key: u64) { st().settle = Some(key); }
pub fn running() -> bool { unsafe { (*(&raw const S)).as_ref().is_some_and(|s| !s.tracks.is_empty() || s.settle.is_some()) } }

#[cfg(test)] mod tests {
    use super::*;
    fn r(l: i32, t: i32, rr: i32, b: i32) -> Rect { Rect { left: l, top: t, right: rr, bottom: b } }
    fn reset() { unsafe { *(&raw mut S) = None; } }
    #[test] fn a_click_means_the_tab_that_is_seen() {
        let (a, b, c) = (r(0, 0, 100, 40), r(100, 0, 200, 40), r(200, 0, 300, 40));
        // At rest both agree.
        assert_eq!(pick(&[a, b], &[Some(a), Some(b)], 0, 150, 10), Some((1, b)));
        assert_eq!(pick(&[a, b], &[Some(a), Some(b)], 0, 250, 10), None);
        // Tab 1 just opened in front of tab 2, which is still drawn in its old place: a click there means tab 2, at its drawn place.
        assert_eq!(pick(&[a, b, c], &[Some(a), None, Some(b)], 0, 190, 10), Some((2, b)));
        // A tab before it closed and nothing is drawn under the pointer yet: the tab arriving there (quick closes).
        assert_eq!(pick(&[a, b], &[Some(a), Some(r(195, 0, 295, 40))], 0, 190, 10), Some((1, b)));
        // Gliding tabs overlap: the selected one is drawn on top.
        assert_eq!(pick(&[a, b, c], &[Some(a), Some(r(140, 0, 240, 40)), Some(r(120, 0, 220, 40))], 1, 180, 10), Some((1, b)));
        assert_eq!(pick(&[a, b, c], &[Some(a), Some(r(140, 0, 240, 40)), Some(r(120, 0, 220, 40))], 2, 180, 10).map(|p| p.0), Some(2));
        // A tab folded away since the last paint is not clickable.
        assert_eq!(pick(&[a, r(0, 0, 0, 0)], &[Some(a), Some(b)], 0, 150, 10), None);
    }
    // One test drives the shared state through its cases in order (the module keeps one strip's state, like the window).
    #[test] fn strip_motion() {
        reset();
        let a = r(0, 0, 100, 40); let b = r(100, 0, 200, 40); let c = r(200, 0, 300, 40);
        // First paint: nothing animates.
        let out = display(&[(1, a), (2, b)], &[1, 2], false, 1000, true, None);
        assert_eq!(out.iter().map(|s| s.rect).collect::<Vec<_>>(), vec![a, b]); assert!(!running());
        // A new tab in front: the others glide right, the new one opens in place (clipped, starting with no width).
        let out = display(&[(3, a), (1, b), (2, c)], &[3, 1, 2], false, 1000, true, None);
        assert_eq!(out[0].rect, a); assert_eq!(out[0].clip, Some(Rect { right: 0, ..a })); assert_eq!(out[1].rect, a); assert_eq!(out[2].rect, b); assert!(running());
        let out = display(&[(3, a), (1, b), (2, c)], &[3, 1, 2], false, 1080, true, None);
        assert!(out[1].rect.left > 0 && out[1].rect.left < 100, "midway {:?}", out[1].rect); assert!(out[0].clip.unwrap().right > 0);
        let out = display(&[(3, a), (1, b), (2, c)], &[3, 1, 2], false, 1200, true, None);
        assert_eq!(out.iter().map(|s| (s.rect, s.clip)).collect::<Vec<_>>(), vec![(a, None), (b, None), (c, None)]); assert!(!running());
        // A second new tab while the first still opens: the first keeps opening to the same end time, not restarted.
        let d = r(300, 0, 400, 40); let e = r(400, 0, 500, 40);
        display(&[(3, a), (1, b), (2, c), (4, d)], &[3, 1, 2, 4], false, 1210, true, None);
        display(&[(3, a), (1, b), (2, c), (4, d)], &[3, 1, 2, 4], false, 1230, true, None);
        display(&[(3, a), (1, b), (2, c), (4, d), (5, e)], &[3, 1, 2, 4, 5], false, 1250, true, None);
        let out = display(&[(3, a), (1, b), (2, c), (4, d), (5, e)], &[3, 1, 2, 4, 5], false, 1371, true, None);
        assert_eq!((out[3].rect, out[3].clip), (d, None)); assert_eq!(out[4].rect, e); assert!(out[4].clip.is_some());
        display(&[(3, a), (1, b), (2, c)], &[3, 1, 2], false, 1290, true, None);
        // Scrolling (same structure, moved geometry) snaps.
        let shift = |x: Rect| Rect { left: x.left - 50, right: x.right - 50, ..x };
        let out = display(&[(3, shift(a)), (1, shift(b)), (2, shift(c))], &[3, 1, 2], false, 1300, true, None);
        assert_eq!(out[1].rect, shift(b)); assert!(!running());
        // Motion off: snaps.
        let out = display(&[(1, a), (2, b)], &[1, 2], false, 1400, false, None);
        assert_eq!(out[0].rect, a); assert!(!running());
        // A dragged tab is drawn where the pointer holds it; dropping settles it into its slot.
        let held = r(140, 0, 240, 40);
        let out = display(&[(1, a), (2, b)], &[1, 2], false, 1500, true, Some((2, held)));
        assert_eq!(out[1].rect, held);
        settle(2); assert!(running());
        let out = display(&[(1, a), (2, b)], &[1, 2], false, 1500, true, None);
        assert_eq!(out[1].rect, held);
        let out = display(&[(1, a), (2, b)], &[1, 2], false, 1700, true, None);
        assert_eq!(out[1].rect, b); assert!(!running());
        // Many tabs at once (session restore) snap.
        let many: Vec<(u64, Rect)> = (10..20).map(|i| (i, r(0, (i as i32) * 48, 200, (i as i32) * 48 + 44))).collect();
        let sig: Vec<u64> = many.iter().map(|x| x.0).collect();
        let out = display(&many, &sig, true, 1800, true, None); // orientation change: snaps too
        let mut sig2 = sig.clone(); sig2.push(99); let mut more = many.clone();
        for i in 20..30 { more.push((i, r(0, i as i32 * 48, 200, i as i32 * 48 + 44))); sig2.push(i); }
        let out2 = display(&more, &sig2, true, 1800, true, None);
        assert!(out.iter().all(|s| s.clip.is_none()) && out2.iter().all(|s| s.clip.is_none())); assert!(!running());
        reset();
    }
}
