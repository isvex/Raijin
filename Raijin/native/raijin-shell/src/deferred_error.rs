// Error boxes requested from anywhere (including WebView2 completion callbacks) are queued here and shown by the main message
// loop. A MessageBox run inside a COM callback starts a nested message loop in the middle of the caller: other events and
// timers then run against state the caller read earlier (a tab index, a borrowed tab), so the caller resumes on stale data.
// The queue is bounded and drops an immediate repeat, so a failing loop cannot stack dialogs.
use std::collections::VecDeque;

const MAX_QUEUED: usize = 8;
static mut QUEUE: VecDeque<String> = VecDeque::new();

fn queue() -> &'static mut VecDeque<String> {
    unsafe { &mut *(&raw mut QUEUE) }
}

/// Queues the text; false when it was dropped (queue full or the same text is already the newest entry).
pub fn push(text: &str) -> bool {
    push_into(queue(), text)
}
/// Everything queued so far, oldest first.
pub fn take() -> Vec<String> {
    queue().drain(..).collect()
}

fn push_into(list: &mut VecDeque<String>, text: &str) -> bool {
    if list.len() >= MAX_QUEUED || list.back().is_some_and(|last| last == text) {
        return false;
    }
    list.push_back(text.to_string());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_queue_is_ordered_bounded_and_drops_an_immediate_repeat() {
        let mut list = VecDeque::new();
        assert!(
            push_into(&mut list, "a")
                && push_into(&mut list, "b")
                && !push_into(&mut list, "b")
                && push_into(&mut list, "a")
        );
        for i in 0..20 {
            push_into(&mut list, &format!("n{i}"));
        }
        assert_eq!(list.len(), MAX_QUEUED, "never more than the bound");
        assert_eq!(list.front().map(String::as_str), Some("a"), "oldest first");
        assert!(
            !push_into(&mut list, "late"),
            "full queue drops new text instead of growing"
        );
    }
}
