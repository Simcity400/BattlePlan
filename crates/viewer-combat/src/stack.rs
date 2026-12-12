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

#[cfg(test)]
mod tests {
    use super::*;

    fn settled(stack: &mut Stack, open: &[Pane]) -> Vec<Pane> {
        stack.settle(|pane| open.contains(&pane));
        stack.order().to_vec()
    }

    #[test]
    fn the_pane_last_opened_or_pressed_is_on_top_and_every_pane_is_above_the_fixed_controls() {
        let mut stack = Stack::default();
        assert_eq!(settled(&mut stack, &[Pane::Modes]), [Pane::Modes]);
        assert_eq!(settled(&mut stack, &[Pane::Modes, Pane::Find]), [Pane::Modes, Pane::Find], "Find opened over the open modes list is above it, as the game raises Find as it opens");
        assert!(stack.above(Pane::Find, Some(Pane::Modes)));
        assert!(!stack.above(Pane::Modes, Some(Pane::Find)));
        stack.raise(Pane::Modes);
        assert_eq!(stack.order(), [Pane::Find, Pane::Modes], "pressing the list brings it back over Find");
        assert_eq!(settled(&mut stack, &[Pane::Modes, Pane::Find, Pane::Window]), [Pane::Find, Pane::Modes, Pane::Window], "a game window opened last is on top");
        assert_eq!(stack.top(), Some(Pane::Window));
        assert_eq!(settled(&mut stack, &[Pane::Find, Pane::Window]), [Pane::Find, Pane::Window], "a closed pane leaves the order and the others keep theirs");
        assert_eq!(settled(&mut stack, &[Pane::Find, Pane::Window, Pane::Modes]), [Pane::Find, Pane::Window, Pane::Modes], "a pane opened again comes in on top");
        for pane in Pane::ALL {
            assert!(stack.above(pane, None), "{pane:?} is above the mode cluster and the minimap");
        }
        stack.raise(Pane::Window);
        stack.settle(|_| false);
        assert_eq!(stack.order(), [], "nothing is open");
        assert!(!stack.above(Pane::Find, None), "a closed pane is above nothing");
        stack.raise(Pane::Find);
        assert_eq!(stack.order(), [], "pressing a closed pane opens nothing");
    }
}
