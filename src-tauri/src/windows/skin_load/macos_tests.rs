use std::cell::Cell;

use super::expose_after_input;

#[test]
fn reveal_installs_input_before_exposing_the_frame() {
    let click_through = Cell::new(true);
    expose_after_input(
        || {
            click_through.set(false);
            Ok(())
        },
        || {
            assert!(
                !click_through.get(),
                "painted controls can already receive input"
            );
        },
    )
    .unwrap();

    let result = expose_after_input(
        || Err("could not sample the cursor".to_owned()),
        || panic!("must not expose with an unknown input region"),
    );
    assert!(result.is_err());
}
