#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    Window,
    Modes,
    Find,
}

impl Pane {
    pub const ALL: [Pane; 3] = [Pane::Window, Pane::Modes, Pane::Find];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Stack {
    order: Vec<Pane>,
}

impl Stack {
    pub fn settle(&mut self, open: impl Fn(Pane) -> bool) {
        self.order.retain(|pane| open(*pane));
        for pane in Pane::ALL {
            if open(pane) && !self.order.contains(&pane) {
                self.order.push(pane);
            }
        }
    }

    pub fn raise(&mut self, pane: Pane) {
        if let Some(at) = self.order.iter().position(|held| *held == pane) {
            let pane = self.order.remove(at);
            self.order.push(pane);
        }
    }

    pub fn order(&self) -> &[Pane] {
        &self.order
    }

    pub fn top(&self) -> Option<Pane> {
        self.order.last().copied()
    }

    pub fn above(&self, pane: Pane, under: Option<Pane>) -> bool {
        let at = |pane: Pane| self.order.iter().position(|held| *held == pane);
        match (at(pane), under) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(pane), Some(under)) => at(under).is_none_or(|under| pane > under),
        }
    }
}
