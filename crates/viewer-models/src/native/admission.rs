use crate::native::Queue;

#[derive(Default)]
pub(super) struct Admission {
    meshes: Vec<Option<[bool; 2]>>,
}

impl Admission {
    pub(super) fn of(
        &mut self,
        mesh: usize,
        nodes: impl IntoIterator<Item = usize>,
        flags: &[Option<[bool; 2]>],
    ) -> Option<[bool; 2]> {
        if let Some(Some(known)) = self.meshes.get(mesh) {
            return Some(*known);
        }
        let mut any = [false; 2];
        for node in nodes {
            let [regular, alternate] = (*flags.get(node)?)?;
            any[0] |= regular;
            any[1] |= alternate;
        }
        if self.meshes.len() <= mesh {
            self.meshes.resize(mesh + 1, None);
        }
        self.meshes[mesh] = Some(any);
        Some(any)
    }
}

pub(super) fn passes_over(queue: Queue, forced: bool, admits: [bool; 2]) -> bool {
    let regular = admits[0] && !forced;
    let alternate = admits[1] || forced;
    match queue {
        Queue::Regular => !regular && alternate,
        Queue::Alternate => !alternate && regular,
        Queue::Caster => false,
    }
}
