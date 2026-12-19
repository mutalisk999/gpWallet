//! Pure formatting unit tests (kept outside `widgets.rs` because the GPUI
//! prelude exports a `test` attribute macro that shadows `#[test]`).

use crate::widgets::{fmt_units, format_time, short_addr, short_txid};

#[test]
fn fmt_units_cases() {
    assert_eq!(fmt_units("100000000", 8), "1");
    assert_eq!(fmt_units("123456789", 8), "1.23456789");
    assert_eq!(fmt_units("1", 8), "0.00000001");
    assert_eq!(fmt_units("0", 18), "0");
    assert_eq!(fmt_units("1500000", 6), "1.5");
    assert_eq!(fmt_units("42", 0), "42");
    assert_eq!(fmt_units("abc", 6), "abc");
}

#[test]
fn time_and_shortening() {
    assert_eq!(format_time(0), "1970-01-01 00:00 UTC");
    assert_eq!(format_time(1_700_000_000), "2023-11-14 22:13 UTC");
    assert_eq!(
        short_addr("0x9858EfFD232B4033E47d90003D41EC34EcaEda94"),
        "0x9858EfFD…EcaEda94"
    );
    assert_eq!(
        short_txid("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        "aaaaaaaaaaaa…aaaaaaaaaa"
    );
}
