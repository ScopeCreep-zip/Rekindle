//! A window's menu live values (plan item 14): the status and skin chosen,
//! the skins to choose from, the window's Always on Top, and what its
//! items act on (`MenuLive`, carried with the window's signals). The menu
//! shapes are served on the shell; these complete them.

use std::sync::OnceLock;

use rekindle_skin::{builtin, conform};
use rekindle_types::dto::skin_action::{ChosenSkin, SkinAction};
use rekindle_types::dto::skin_menu::{live, MenuLive, MenuNodeBase, MenuRadioOption, MenuTarget};
use rekindle_types::dto::skin_run::SkinSelection;
use rekindle_types::presence::SessionStatus;

use super::capability::SkinWorld;

/// The built-ins' (id, shown name), read once.
fn builtins() -> &'static [(String, String)] {
    static NAMES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut choices = Vec::new();
        for pack in &builtin::PACKS {
            let Some(manifest) = rekindle_skin::package::read(pack.bytes)
                .ok()
                .and_then(|package| rekindle_skin::manifest::served(&package).ok())
            else {
                continue;
            };
            let id = format!("{}{}", builtin::PREFIX, pack.id);
            let has_alternate = id == conform::SOURCE;
            choices.push((id, rekindle_skin::skin_tree::brand::name(&manifest.name)));
            if has_alternate {
                choices.push((conform::ID.to_owned(), conform::NAME.to_owned()));
            }
        }
        choices
    })
}

/// The Status radio's value for `status` (its options' `value`s).
#[must_use]
pub(crate) const fn status_value(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Online => "online",
        SessionStatus::Away => "away",
        SessionStatus::Busy => "busy",
        SessionStatus::Invisible | SessionStatus::Offline => "invisible",
    }
}

/// What a window's items act on: its selection, resolved.
fn target(selection: Option<&SkinSelection>) -> Option<MenuTarget> {
    Some(match selection? {
        SkinSelection::Friend { public_key } => MenuTarget::Friend {
            key: public_key.clone(),
        },
        SkinSelection::Group { group_id } => MenuTarget::Group {
            id: group_id.clone(),
        },
        SkinSelection::Community { community, .. } => MenuTarget::Community {
            id: community.clone(),
        },
        SkinSelection::Server { game_id, address } => MenuTarget::Server {
            game_id: *game_id,
            address: address.clone(),
        },
        SkinSelection::FriendGroup { .. }
        | SkinSelection::Transfer { .. }
        | SkinSelection::Media { .. } => return None,
    })
}

/// The live values for a window showing `selection`, whose Always on Top
/// is `on_top`.
pub(crate) fn of(world: &SkinWorld, selection: Option<&SkinSelection>, on_top: bool) -> MenuLive {
    let mut menu = MenuLive {
        target: target(selection),
        ..MenuLive::default()
    };
    if let Some(status) = world.status {
        menu.selected
            .insert(live::STATUS.to_owned(), status_value(status).to_owned());
    }
    if let Some(skin) = &world.skin {
        menu.selected.insert(live::SKIN.to_owned(), skin.clone());
    }
    let skins = builtins()
        .iter()
        .chain(world.library.iter())
        .map(|(id, name)| MenuRadioOption {
            base: MenuNodeBase {
                id: format!("tools.skin.{id}"),
                label: name.clone(),
                refusal: None,
                danger: false,
                target: None,
                acts_on: None,
                needs: None,
            },
            value: id.clone(),
            run: SkinAction::UseSkin(ChosenSkin { id: id.clone() }),
        })
        .collect();
    menu.choices.insert(live::SKIN.to_owned(), skins);
    menu.checked.insert(live::ALWAYS_ON_TOP.to_owned(), on_top);
    menu
}

#[cfg(test)]
mod tests {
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
}
