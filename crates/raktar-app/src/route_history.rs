//! Route history of spec 08 B35 to B40.

use crate::route_view::{Route, RouteAction};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteHistory {
    current: Route,
    older: Vec<Route>,
}

impl Default for RouteHistory {
    fn default() -> Self {
        Self::new()
    }
}

impl RouteHistory {
    pub fn new() -> Self {
        Self {
            current: Route::Home,
            older: Vec::new(),
        }
    }

    pub fn current(&self) -> &Route {
        &self.current
    }

    pub fn entries(&self) -> Vec<&Route> {
        self.older
            .iter()
            .chain(std::iter::once(&self.current))
            .collect()
    }

    pub fn apply(&self, action: RouteAction, route: Route) -> Self {
        match action {
            RouteAction::Open => self.open(route),
            RouteAction::Replace => self.replace(route),
        }
    }

    pub fn open(&self, route: Route) -> Self {
        if route == self.current {
            return self.clone();
        }
        let mut older = self.older.clone();
        older.push(self.current.clone());
        Self {
            current: route,
            older,
        }
    }

    pub fn replace(&self, route: Route) -> Self {
        Self {
            current: route,
            older: self.older.clone(),
        }
    }
}
