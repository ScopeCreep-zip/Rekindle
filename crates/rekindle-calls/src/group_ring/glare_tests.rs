use super::{compete, Glare};

#[test]
fn equal_competing_handles_close_both() {
    assert_eq!(compete("abc", "abc"), Glare::CloseBoth);
    assert_eq!(compete("abc", "def"), Glare::Replace);
    assert_eq!(compete("def", "abc"), Glare::Keep);
}
