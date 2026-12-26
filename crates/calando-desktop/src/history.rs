//! Back and forward through pages, as in a browser (`docs/design.md` section 1). Each entry
//! keeps the item that had focus and the scroll position, so going back puts them back.

// Until the album page of step 4.6 there is one page, so nothing opens a page or reads a
// visit's focus and scroll yet.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
pub struct Visit<P> {
    pub page: P,
    pub focus: i32,
    pub scroll: f32,
}

#[derive(Debug)]
pub struct History<P> {
    back: Vec<Visit<P>>,
    forward: Vec<Visit<P>>,
}

impl<P> Default for History<P> {
    fn default() -> Self {
        Self {
            back: Vec::new(),
            forward: Vec::new(),
        }
    }
}

impl<P> History<P> {
    /// A new page is opened from `leaving`: forward history is dropped, as in browsers.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn open(&mut self, leaving: Visit<P>) {
        self.back.push(leaving);
        self.forward.clear();
    }

    pub fn back(&mut self, leaving: Visit<P>) -> Option<Visit<P>> {
        let to = self.back.pop()?;
        self.forward.push(leaving);
        Some(to)
    }

    pub fn forward(&mut self, leaving: Visit<P>) -> Option<Visit<P>> {
        let to = self.forward.pop()?;
        self.back.push(leaving);
        Some(to)
    }

    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(page: &'static str, focus: i32) -> Visit<&'static str> {
        Visit {
            page,
            focus,
            scroll: focus as f32 * 10.0,
        }
    }

    #[test]
    fn empty_history_goes_nowhere() {
        let mut h = History::default();
        assert!(!h.can_back() && !h.can_forward());
        assert_eq!(h.back(at("library", 0)), None);
        assert_eq!(h.forward(at("library", 0)), None);
        assert!(!h.can_back() && !h.can_forward());
    }

    #[test]
    fn back_and_forward_return_focus_and_scroll() {
        let mut h = History::default();
        h.open(at("library", 7));
        assert!(h.can_back() && !h.can_forward());
        assert_eq!(h.back(at("album", 2)), Some(at("library", 7)));
        assert!(!h.can_back() && h.can_forward());
        assert_eq!(h.forward(at("library", 5)), Some(at("album", 2)));
        assert_eq!(h.back(at("album", 3)), Some(at("library", 5)));
    }

    #[test]
    fn opening_a_page_drops_forward_history() {
        let mut h = History::default();
        h.open(at("library", 0));
        h.open(at("album", 0));
        assert_eq!(h.back(at("search", 0)), Some(at("album", 0)));
        h.open(at("album", 1));
        assert!(!h.can_forward());
        assert_eq!(h.back(at("artist", 0)), Some(at("album", 1)));
        assert_eq!(h.back(at("album", 1)), Some(at("library", 0)));
        assert_eq!(h.back(at("library", 0)), None);
    }
}
