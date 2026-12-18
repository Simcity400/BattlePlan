pub use engine_native_memory::governance_batch::*;
use engine_native_memory::batch_fallback::Batch;
use engine_native_memory::memory::{Memory, RecordLayout, RecordSources};

const ASSIGNED_FIELDS: [engine_native_memory::memory::RecordField; 7] = [
    crate::ctechnology::FIELDS[0],
    crate::ctechnology::FIELDS[1],
    crate::ctechnology::FIELDS[2],
    crate::ctechnology::FIELDS[3],
    crate::ctechnology::FIELDS[4],
    crate::ctechnology::FIELDS[5],
    engine_native_memory::memory::RecordField {
        source_offset: crate::ctechnology::APPLIED_SPEED_BONUS,
        destination_offset: 56,
        len: 24,
    },
];
const ASSIGNED_LAYOUT: RecordLayout<'static> = RecordLayout::new(&ASSIGNED_FIELDS, 80).unwrap();
const TECHNOLOGY_LAYOUT: RecordLayout<'static> =
    RecordLayout::new(&crate::ctechnology::FIELDS, 56).unwrap();
const TEMPLATE_FIELDS: [engine_native_memory::memory::RecordField; 3] = engine_native_memory::memory::packed_fields([
    (crate::ctechnology_template::ID, 32),
    (crate::ctechnology_template::DATABASE_INDEX, 8),
    (crate::ctechnology_template::YEAR, 16),
]);
const TEMPLATE_LAYOUT: RecordLayout<'static> = RecordLayout::new(&TEMPLATE_FIELDS, 56).unwrap();
const IDENTITY_FIELDS: [engine_native_memory::memory::RecordField; 1] =
    engine_native_memory::memory::packed_fields([(crate::ctechnology_template::DATABASE_INDEX, 8)]);
const IDENTITY_LAYOUT: RecordLayout<'static> = RecordLayout::new(&IDENTITY_FIELDS, 8).unwrap();

pub(crate) struct Assignments([Records<'static>; 4]);
impl Assignments {
    pub(crate) fn gather(
        memory: &impl Memory,
        roster: engine_native_memory::cpdx_array::Array,
        len: usize,
        inputs: bool,
    ) -> Self {
        let pointers = Records::gather(
            memory,
            Batch::GovernanceSlotPointers,
            RecordSources::Strided {
                base: roster.data,
                stride: 8,
                count: len,
            },
            &POINTER_LAYOUT,
        );
        let targets = pointers.targets(0);
        let slots = Records::gather(
            memory,
            Batch::GovernanceSlots,
            RecordSources::Pointers(&targets),
            &crate::cresearch_slot::LAYOUT,
        );
        let targets = slots.targets(crate::cresearch_slot::TECHNOLOGY);
        let technologies = Records::gather(
            memory,
            Batch::GovernanceAssignedTechnologies,
            RecordSources::Pointers(&targets),
            if inputs {
                &ASSIGNED_LAYOUT
            } else {
                &TECHNOLOGY_LAYOUT
            },
        );
        let targets = technologies.targets(crate::ctechnology::TEMPLATE);
        let templates = Records::gather(
            memory,
            Batch::GovernanceAssignedTemplates,
            RecordSources::Pointers(&targets),
            if inputs {
                &TEMPLATE_LAYOUT
            } else {
                &IDENTITY_LAYOUT
            },
        );
        Self([pointers, slots, technologies, templates])
    }
    pub(crate) fn view<'a, M: Memory>(&'a self, source: &'a M) -> View<'a, 'static, M> {
        view(&self.0, source)
    }
}
