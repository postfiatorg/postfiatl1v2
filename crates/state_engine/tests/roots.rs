use postfiat_state_engine::{bare_root, wrap};
#[test]
fn canonical_vectors_and_duplicate_rejection() {
    let empty = bare_root(std::iter::empty::<(&[u8], &[u8])>()).unwrap();
    assert_eq!(empty, [0; 48]);
    let a = (b"a".as_slice(), b"".as_slice());
    let b = (b"b".as_slice(), b"v".as_slice());
    let single = bare_root([a]).unwrap();
    assert_eq!(hex::encode(single),"06015720c721b09e2591388ee58c5729a0780ad8b0f4a837f3a09d682529bf52aa25c7e6656f04638475c7845098b866");
    assert_eq!(hex::encode(wrap(b"T",&[0;48],1,&single).unwrap()),"342a900ce8fb1054020da7ab9696c4a0bfac00accff1536085e3f699815e4d3936ec93e55ca6ba5912b34b705fde4fbd");
    assert_eq!(hex::encode(bare_root([b,a]).unwrap()),"22869d07be2393d3591d5ae6ec0434a12af583e43ebbe61d0575e9cb196830c29b59e7ed790c50272c3596af9a1fd0a2");
    assert!(bare_root([a, a]).is_err());
}
