use super::{authored, CallControl as C};
use crate::{builtin, manifest, package, validate};
use rekindle_types::dto::skin::SkinWindow;

fn controls(id: &str) -> Vec<C> {
    let pack = builtin::PACKS.iter().find(|pack| pack.id == id).unwrap();
    let canonical = validate::run(pack.bytes).unwrap();
    let package = package::read(&canonical.bytes).unwrap();
    let skin = manifest::served(&package).unwrap();
    authored(&skin.windows[&SkinWindow::Chat])
}

#[test]
fn distinguishes_full_call_sets_from_answer_only_info_buttons() {
    assert_eq!(
        controls("symbiosis"),
        [C::Start, C::Join, C::Cancel, C::End]
    );
    assert_eq!(controls("onyx"), [C::Start, C::Join, C::End]);
    assert_eq!(controls("combat"), [C::Join]);
    assert_eq!(controls("xglow"), [C::Join]);
}
