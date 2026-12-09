use super::*;

#[test]
fn a_capture_identity_reads_back_and_another_version_is_refused() {
    let identity = Identity { schema: [7; 32], campaign: b"campaign".to_vec(), content: vec![1, 2, 3], capture_mode: 1 };
    let bytes = identity.chain_bytes().unwrap();
    assert_eq!(Identity::read_capture(&bytes).unwrap(), identity);
    let mut other = bytes;
    other[0] = 12;
    assert!(Identity::read_capture(&other).unwrap_err().to_string().contains("version 12"));
}
