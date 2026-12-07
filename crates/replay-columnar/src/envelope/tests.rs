use super::*;

#[test]
fn capture_identity_preserves_the_campaign_across_capture_versions() {
    let identity = Identity { schema: [7; 32], campaign: b"campaign".to_vec(), content: vec![1, 2, 3], capture_mode: 1 };
    let mut older = identity.chain_bytes().unwrap();
    older[0] = (CAPTURE_IDENTITY_VERSION - 1) as u8;
    assert_eq!(Identity::read_capture(&older).unwrap(), identity);
    assert_eq!(Identity::read_capture(&identity.chain_bytes().unwrap()).unwrap(), identity);
}
