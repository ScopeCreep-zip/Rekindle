//! Every label slot's backing over its own art (plan E7.7.7, V2).

use super::*;
use crate::serve::active_resolved;

const BUILTINS: [&str; 11] = [
    "symbiosis",
    "xfire-classic",
    "combat",
    "onyx",
    "spacecowboy",
    "stealthx",
    "total-chaos",
    "xslimfire",
    "alloy",
    "simple-x",
    "xglow",
];

/// Built-in `b`'s label grounds and the label CSS its skin layer carries.
fn builtin_labels(b: &str) -> (BTreeMap<String, TitleGround>, String) {
    let (_, builtin) =
        crate::builtin::find(&format!("{}{b}", crate::builtin::PREFIX)).expect("a built-in");
    let p = crate::package::read(builtin.bytes).expect("package");
    let m = crate::manifest::parse(&p).expect("manifest");
    let (_, resolved) = active_resolved(&p, &m).expect("tokens");
    let images: BTreeMap<String, Vec<u8>> =
        p.files().map(|(n, b)| (n.to_owned(), b.to_vec())).collect();
    (
        label_grounds(&m, &images, &resolved),
        label_css(&m, &images, &resolved),
    )
}

#[test]
fn the_skin_layer_sets_a_band_only_where_the_art_fails_its_labels() {
    for b in BUILTINS {
        let (grounds, css) = builtin_labels(b);
        for (id, g) in &grounds {
            let n = css.matches(&format!("{}:", band_property(id))).count();
            assert_eq!(n, usize::from(!g.bare()), "{b} {id} {g:?}");
        }
        assert_eq!(
            css.is_empty(),
            grounds.values().all(TitleGround::bare),
            "{b}"
        );
    }
}

/// Symbiosis's status bar art meets 4.5:1 under its labels (6.00:1): the
/// served sheet sets no band for it, so nothing is drawn behind its text.
#[test]
fn a_label_over_art_that_meets_its_floor_serves_no_backing() {
    let (_, builtin) = crate::builtin::find("builtin:symbiosis").expect("a built-in");
    let sheet = crate::serve::stylesheet(builtin.bytes, &"0".repeat(64)).expect("sheet");
    assert!(
        !sheet.css.contains(&band_property("statusbar")),
        "{}",
        sheet.css
    );
}

/// Symbiosis's community sidebar header art fails under its labels
/// (1.42:1): the served sheet sets its band exactly once, to the slot's
/// backing, which the container paints once across its whole strip.
#[test]
fn a_label_over_failing_art_serves_one_band_for_the_region() {
    let (_, builtin) = crate::builtin::find("builtin:symbiosis").expect("a built-in");
    let sheet = crate::serve::stylesheet(builtin.bytes, &"0".repeat(64)).expect("sheet");
    let id = "community.sidebar-header";
    let decl = format!("{}: var({});", band_property(id), backing_property(id));
    assert_eq!(
        sheet.css.matches(&band_property(id)).count(),
        1,
        "{}",
        sheet.css
    );
    assert!(sheet.css.contains(&decl), "{}", sheet.css);
}

#[test]
fn each_builtin_bands_only_the_labelled_slots_its_art_fails() {
    let got: Vec<String> = BUILTINS
        .iter()
        .map(|b| {
            let (grounds, _) = builtin_labels(b);
            let parts: Vec<String> = grounds
                .iter()
                .map(|(id, g)| {
                    let mark = if g.bare() { "bare" } else { "kept" };
                    format!("{id}={}:{mark}", g.worst_x100)
                })
                .collect();
            format!("{b}: {}", parts.join(" "))
        })
        .collect();
    // Worst pixel x100 under each labelled slot's labels (SC 1.4.3 floor
    // 450, 300 large); `kept` is a slot whose band the skin layer sets (one
    // band behind its text row), `bare` one with none. Xfire Classic's
    // header art keeps every band (its
    // worst pixels under the label rows, over a white desktop or its light
    // fill, are 1.00-4.06:1 under its label colours). The worst pixels
    // moved with the pack roles each pack now derives (PR #54 item 12b):
    // the walks settle the label colours against those fills, and again
    // with the semantic hue band and the derived links (roles slice 2 items
    // 1 and 2: Alloy's grounds, Simple X's and XGlow's links), and with the
    // body roles each pack now derives (item 6).
    let want = [
        "symbiosis: buddylist.actionbar=306:kept buddylist.group-header=945:bare buddylist.infobar=132:kept buddylist.menubar=986:bare chat.group-header=802:bare chat.input=327:kept chat.toolbar=410:kept community.category-header=945:bare community.channel-header=301:kept community.member-group-header=945:bare community.sidebar-header=142:kept statusbar=600:bare",
        "xfire-classic: buddylist.actionbar=100:kept buddylist.group-header=283:kept buddylist.infobar=128:kept buddylist.menubar=100:kept chat.group-header=232:kept chat.toolbar=100:kept community.category-header=355:kept community.channel-header=100:kept community.member-group-header=314:kept community.sidebar-header=128:kept statusbar=470:bare",
        "combat: buddylist.group-header=1099:bare buddylist.infobar=101:kept chat.group-header=107:kept chat.toolbar=127:kept community.category-header=191:kept community.channel-header=200:kept community.member-group-header=1099:bare community.sidebar-header=135:kept",
        "onyx: buddylist.actionbar=241:kept buddylist.group-header=302:kept buddylist.menubar=302:kept community.category-header=331:kept community.member-group-header=316:kept statusbar=160:kept",
        "spacecowboy: buddylist.group-header=861:bare community.category-header=861:bare community.member-group-header=861:bare statusbar=194:kept",
        "stealthx: buddylist.group-header=697:bare buddylist.menubar=488:bare chat.group-header=470:bare community.category-header=697:bare community.member-group-header=697:bare",
        "total-chaos: buddylist.actionbar=100:kept buddylist.group-header=895:bare buddylist.menubar=102:kept community.category-header=895:bare community.member-group-header=895:bare",
        "xslimfire: buddylist.group-header=867:bare chat.group-header=697:bare community.category-header=867:bare community.member-group-header=867:bare statusbar=447:kept",
        "alloy: buddylist.group-header=544:bare buddylist.infobar=451:bare community.category-header=544:bare community.member-group-header=544:bare community.sidebar-header=544:bare statusbar=100:kept",
        "simple-x: buddylist.group-header=222:kept buddylist.infobar=122:kept community.category-header=269:kept community.member-group-header=243:kept community.sidebar-header=162:kept statusbar=1001:bare",
        "xglow: buddylist.group-header=1711:bare community.category-header=1711:bare community.member-group-header=1711:bare",
    ];
    assert_eq!(got, want);
}
