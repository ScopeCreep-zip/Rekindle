use rekindle_types::dto::skin_action::{EngineMenu, MenuEntry};

use super::stylesheet;
use crate::builtin;

const ADDRESS: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn every_builtin_serves_cascades_for_its_main_menus() {
    for pack in builtin::PACKS {
        let sheet = stylesheet(pack.bytes, ADDRESS).unwrap();
        for shell in &sheet.shells {
            for (menu, expected) in [
                (EngineMenu::File, &["Friends", "Communities", "Account"][..]),
                (EngineMenu::Tool, &["Preferences", "Skin"][..]),
            ] {
                let cascades: Vec<_> = shell
                    .menus
                    .items(menu)
                    .iter()
                    .filter_map(|entry| match entry {
                        MenuEntry::Submenu(submenu) => {
                            assert!(!submenu.items.is_empty(), "{}", submenu.label);
                            Some(submenu.label.as_str())
                        }
                        MenuEntry::Action(_) => None,
                    })
                    .collect();
                assert_eq!(cascades, expected, "{} {menu:?}", pack.id);
            }
        }
    }
}
