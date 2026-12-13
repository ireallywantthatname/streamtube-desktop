use super::Route;

const LIMIT: usize = 100;

#[derive(Clone, Debug, Default)]
pub struct NavHistory {
    entries: Vec<Route>,
    index: usize,
}

impl NavHistory {
    pub fn new(initial: Route) -> Self {
        Self {
            entries: vec![initial],
            index: 0,
        }
    }

    pub fn current(&self) -> Route {
        self.entries.get(self.index).cloned().unwrap_or(Route::Home)
    }

    pub fn push(&mut self, route: Route) {
        if self.entries.get(self.index) == Some(&route) {
            return;
        }
        self.entries.truncate(self.index + 1);
        self.entries.push(route);
        if self.entries.len() > LIMIT {
            self.entries.remove(0);
        }
        self.index = self.entries.len().saturating_sub(1);
    }

    pub fn can_back(&self) -> bool {
        self.index > 0
    }

    pub fn peek_back(&self) -> Option<&Route> {
        self.index.checked_sub(1).and_then(|i| self.entries.get(i))
    }

    pub fn can_forward(&self) -> bool {
        self.index + 1 < self.entries.len()
    }

    pub fn back(&mut self) -> Option<Route> {
        if !self.can_back() {
            return None;
        }
        self.index -= 1;
        self.entries.get(self.index).cloned()
    }

    pub fn forward(&mut self) -> Option<Route> {
        if !self.can_forward() {
            return None;
        }
        self.index += 1;
        self.entries.get(self.index).cloned()
    }
}
