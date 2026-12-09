use super::*;

#[test]
fn the_accessible_theme_has_a_checked_menu_option() {
    let world = SkinWorld {
        skin: Some(conform::ID.to_owned()),
        ..SkinWorld::default()
    };
    let menu = of(&world, None, false);
    let checked = menu.choices[live::SKIN]
        .iter()
        .filter(|option| option.value == menu.selected[live::SKIN])
        .collect::<Vec<_>>();
    assert_eq!(checked.len(), 1);
    assert_eq!(checked[0].base.label, conform::NAME);
}
