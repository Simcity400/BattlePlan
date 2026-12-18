use super::*;
use crate::value::value_struct;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(any(test, feature = "test-support"), derive(replay_spool::Spooled))]
pub struct ZeroSubjectInputs {
    pub relation_type: Option<u32>,
    pub parties: Option<[Option<u32>; 2]>,
}
value_struct!(ZeroSubjectInputs { relation_type: Option<u32>, parties: Option<[Option<u32>; 2]> });
impl OpaqueValue for ZeroSubjectInputs {}
