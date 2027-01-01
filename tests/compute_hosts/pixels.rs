#[path = "../../runtime/adapters/saanru_compute.rs"]
mod compute;

fn main() {
    let src = [0, 0x12345678, u32::MAX, 0x100, 0];
    let mut dst = [42; 5];
    assert!(compute::map_into(&src[..4], &mut dst[..3]).is_err());
    compute::map_into(&src[..4], &mut dst).unwrap();
    assert_eq!(dst, [0, 7396, 65025, 1, 42]);
    assert!(compute::map_into(&src, &mut dst).is_err());
    unsafe { compute::shutdown() }
}
