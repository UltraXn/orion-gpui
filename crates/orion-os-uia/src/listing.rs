use crate::traits::UiaWindow;

/// Maximum number of visible windows returned by a listing.
pub const MAX_VISIBLE_WINDOWS: usize = 200;
/// Hard cap on the total number of windows (visible + hidden) kept by a listing.
pub const MAX_TOTAL_WINDOWS: usize = 1000;

/// Applies the listing caps so that hidden helper windows ("Default IME", "MSCTFIME UI"...)
/// never push visible ones (or the foreground one) out of the result.
/// Only visible windows count towards `max_visible`; `max_total` bounds memory.
pub fn cap_windows(
    windows: impl IntoIterator<Item = UiaWindow>,
    max_visible: usize,
    max_total: usize,
) -> Vec<UiaWindow> {
    let mut out = Vec::new();
    let mut visible = 0usize;
    for w in windows {
        if out.len() >= max_total {
            break;
        }
        if w.is_visible {
            if visible >= max_visible {
                continue;
            }
            visible += 1;
        }
        out.push(w);
    }
    // The active foreground window always goes first.
    out.sort_by_key(|a| std::cmp::Reverse(a.is_foreground));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(hwnd: u64, visible: bool, fg: bool) -> UiaWindow {
        UiaWindow {
            is_visible: visible,
            is_foreground: fg,
            ..UiaWindow::new(hwnd, format!("w{hwnd}"))
        }
    }

    #[test]
    fn hidden_windows_do_not_consume_the_visible_cap() {
        let mut all: Vec<UiaWindow> = (1..=300).map(|h| win(h, false, false)).collect();
        all.push(win(9999, true, true));
        let capped = cap_windows(all, MAX_VISIBLE_WINDOWS, MAX_TOTAL_WINDOWS);
        assert_eq!(
            capped[0].hwnd, 9999,
            "foreground visible window must survive"
        );
        assert!(capped[0].is_foreground);
    }

    #[test]
    fn visible_cap_and_total_cap_are_enforced() {
        let all: Vec<UiaWindow> = (1..=50).map(|h| win(h, true, false)).collect();
        let capped = cap_windows(all, 10, 1000);
        assert_eq!(capped.iter().filter(|w| w.is_visible).count(), 10);

        let hidden: Vec<UiaWindow> = (1..=50).map(|h| win(h, false, false)).collect();
        assert_eq!(cap_windows(hidden, 10, 20).len(), 20);
    }
}
