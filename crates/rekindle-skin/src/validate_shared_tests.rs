use super::*;

#[test]
fn already_restored_total_chaos_uses_the_same_layout_with_different_archive_framing() {
    let raw = include_bytes!("../builtin/total-chaos.rkskin");
    let package = package::read(raw).unwrap();
    let mut reframed = raw.to_vec();
    let end = reframed.len();
    reframed[end - 2..].copy_from_slice(&1_u16.to_le_bytes());
    reframed.push(b'!');
    let reframed = package::read(&reframed).unwrap();
    let shared = Shared::new(&package).unwrap();
    assert!(shared.matches(&reframed));
}

#[test]
fn a_token_file_used_as_component_art_stays_in_the_layout_inputs() {
    let raw = include_bytes!("../builtin/total-chaos.rkskin");
    let package = package::read(raw).unwrap();
    let mut manifest = manifest::parse(&package).unwrap();
    let name = manifest.variants[0].tokens.clone();
    assert!(colour_files(&manifest).contains(&name));
    let node = manifest
        .windows
        .values_mut()
        .find_map(|window| window.tree.as_mut())
        .and_then(|tree| tree.root.first_mut())
        .unwrap();
    node.art = Some(NodeArt::middle(name.clone(), 1, 1));
    assert!(!colour_files(&manifest).contains(&name));
}
