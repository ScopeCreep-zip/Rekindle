//! The colour roles a skin's components name (plan E7.7.7, the Linux skin
//! survey's item (b): six fan skins rendered the base accent and surfaces).
//!
//! An Xfire colour name is the skin author's own label; the client never
//! read a role from it. The role is the reference: the component (XML
//! `<Component Name=…>`, INI `[section]`) and the attribute that names the
//! colour (`<Component Color=…>`/`ColorGroup=`, `<Text color_selected=…>`,
//! INI `ColorGroup=`/`Text.color_selected=`). Symbiosis labels its colours
//! by role (`ListBGCG`), which [`super::colours::NAMES`] reads; Onyx calls
//! the same list ground `LBGCG`, StealthX `MainListBackColor`, Xglow
//! `Base`. So after the name table, every reference whose component and
//! attribute hold a role in [`COMPONENT_ROLES`] sets that token, unless the name
//! table already set it (a role-named colour wins) or an earlier reference
//! did (file order).
//!
//! The accent: a list's selection is a ground (`color_selected`) and a text
//! (`color_selectedtext`). Symbiosis's selection ground is its blue, the
//! accent. The fan skins select with a near-black ground and their hue on
//! the text (Onyx `Selected` 25,25,25 under green 114,255,0); a neutral
//! fill cannot mark a button, a tab or a focus apart from the panels, so
//! when the selection ground is neutral (channel spread under
//! [`NEUTRAL_SPREAD`]) the selection text's hue is the accent; a
//! selection with no hue in either (Alloy's grey on black) names none. The
//! accent is the selection's chromatic colour (the text's hue when the
//! ground is neutral), on `accent.fill` and `accent.text`. A hue that reads as danger as
//! a fill (D1-D3: a red accent, or one deutan vision confuses with red at
//! its lightness, [`pack_roles::hue_reads_as_danger`]; against the pack's
//! own danger fill when it names one) is kept off `accent.fill`, recorded
//! in the `NOTICE`, and stays on `accent.text`. The fill is then the pack's
//! authored selection ground, when it is neutral or its hue passes (Space
//! Cowboy's and Total Chaos's near-black selection under red and green
//! text), as it is when the selection has no hue at all. The selection
//! text is `selection.text`, the text Xfire drew on that ground. A role
//! still missing is derived from the pack's colours
//! ([`pack_roles::derive`]). Every value then goes through the import's
//! pair-model walk like any other token.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::TokenValue;

use super::super::tree::Node;
use super::super::walk;
use super::colours::absolute;
use super::{descendants, ColourRow};
use crate::access;
use crate::registry::pack_roles;

/// A selection ground whose channels spread less than this is neutral.
pub const NEUTRAL_SPREAD: i16 = 24;

/// The list components (their `Text` selection colours are the accent).
const LISTS: &[&str] = &["BuddyView", "XfireView"];

/// `(components, attribute, token)`; `color_selected`/`color_selectedtext`
/// are the accent ([`accent`]). Attributes compare ASCII-case-insensitively.
pub const COMPONENT_ROLES: &[(&[&str], &str, &str)] = &[
    (LISTS, "colorgroup", "bg.primary"),
    (LISTS, "color", "bg.primary"),
    (LISTS, "text.color_selected", "list.selection.bg"),
    (LISTS, "text.color_selectedtext", "list.selection.text"),
    (LISTS, "text.color_nonfocus", "list.selection.bg-inactive"),
    (&["ChatArea", "GroupChatArea"], "colorgroup", "bg.chat"),
    (&["ChatArea", "GroupChatArea"], "color", "bg.chat"),
    (&["ChatEdit", "GroupChatEdit"], "colorgroup", "bg.input"),
    (&["ChatEdit", "GroupChatEdit"], "color", "bg.input"),
    (INFO, "colorgroup", "profile.bg"),
    (INFO, "color", "profile.bg"),
    (INFO, "text.color", "profile.text"),
    (INFO, "text.color_friend", "profile.friend-text"),
    (INFO, "text.color_offline", "profile.offline-text"),
    (INFO, "text.color_hyperlink", "profile.link"),
    // Xfire draws its links in the InfoView's hyperlink colour: a pack that
    // names no link colour of its own links in that one everywhere.
    (INFO, "text.color_hyperlink", "link"),
    (&["StatusEdit", "Status"], "text.background", "bg.status"),
    (&["StatusEdit", "Status"], "text.color", "text.status"),
];

const INFO: &[&str] = &[
    "InfoView",
    "GroupInfoView",
    "InfoViewTile",
    "InfoInfoView",
    "GroupChatInfoView",
    "MainInfoViewContent",
    "ChatInfoViewContent",
];

/// One reference: `[component] attribute=colour`. A `Text` child's
/// attribute is `text.<attr>` (the INI spelling, `Text.color_selected`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ref {
    pub component: String,
    pub attr: String,
    pub colour: String,
}

/// What one reference did, for the `NOTICE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefsApplied {
    pub reference: Ref,
    pub token: &'static str,
    /// `None`: set; else why the token kept its value.
    pub kept: Option<&'static str>,
}

impl RefsApplied {
    /// The `NOTICE` line.
    #[must_use]
    pub fn describe(&self) -> String {
        let r = &self.reference;
        let what = self.kept.map_or_else(
            || format!("token {}", self.token),
            |why| format!("{} kept: {why}", self.token),
        );
        format!("[{}] {}={} -> {what}", r.component, r.attr, r.colour)
    }
}

/// Every reference of the XML components, in file order: a `Component`'s
/// own `Color`/`ColorGroup` and its `Text` children's attributes.
#[must_use]
pub fn xml_refs(components: &[Node]) -> Vec<Ref> {
    let mut out = Vec::new();
    for c in components.iter().flat_map(|f| descendants(f, "Component")) {
        let Some(name) = c.attr_ci("Name") else {
            continue;
        };
        let mut push = |attr: String, colour: &str| {
            out.push(Ref {
                component: name.to_owned(),
                attr,
                colour: colour.to_owned(),
            });
        };
        for (k, v) in &c.attrs {
            push(k.to_ascii_lowercase(), v);
        }
        for t in c
            .children
            .iter()
            .filter(|n| n.name.eq_ignore_ascii_case("Text"))
        {
            for (k, v) in &t.attrs {
                push(format!("text.{}", k.to_ascii_lowercase()), v);
            }
        }
    }
    out
}

fn is(list: &[&str], name: &str) -> bool {
    list.iter().any(|n| n.eq_ignore_ascii_case(name))
}

/// Every role `r` sets (an InfoView hyperlink sets two).
fn roles(r: &Ref) -> impl Iterator<Item = &'static str> + '_ {
    COMPONENT_ROLES
        .iter()
        .filter(|(cs, a, _)| is(cs, &r.component) && r.attr.eq_ignore_ascii_case(a))
        .map(|(_, _, t)| *t)
}

/// Whether a channel spread marks `c` as having a hue.
fn has_hue(c: &ColourRow) -> bool {
    let (hi, lo) = (c.value.iter().max(), c.value.iter().min());
    hi.zip(lo).is_some_and(|(h, l)| h - l >= NEUTRAL_SPREAD)
}

/// The accent references, `(token, ref, fallback)`, from the first list's
/// selection: its chromatic colour on `accent.fill` and `accent.text`; its
/// ground on `accent.fill` as the fallback, when the selection has no hue
/// or its hue is refused there; and its text on `selection.text`.
fn accent<'r>(refs: &'r [Ref], rows: &[ColourRow]) -> Vec<(&'static str, &'r Ref, bool)> {
    let pick = |attr: &str| {
        refs.iter().find(|r| {
            is(LISTS, &r.component)
                && r.attr.eq_ignore_ascii_case(attr)
                && rows.iter().any(|c| c.name == r.colour)
        })
    };
    let (ground, text) = (pick("text.color_selected"), pick("text.color_selectedtext"));
    let chromatic = |r: &&Ref| rows.iter().any(|c| c.name == r.colour && has_hue(c));
    let hue = ground.filter(chromatic).or_else(|| text.filter(chromatic));
    let fallback = ground.filter(|g| hue.is_none_or(|h| h.colour != g.colour));
    [
        ("accent.fill", hue, false),
        ("accent.fill", fallback, true),
        ("accent.text", hue, false),
        ("selection.text", text, false),
    ]
    .into_iter()
    .filter_map(|(t, r, f)| r.map(|r| (t, r, f)))
    .collect()
}

/// Whether `rgb` as the accent fill would read as danger (D1-D3): against
/// the pack's danger fill when it names one, else by its hue alone
/// ([`pack_roles::hue_reads_as_danger`]); a neutral ground never does by
/// hue (a derived danger takes a lightness apart from it).
fn reads_as_danger(tokens: &BTreeMap<String, TokenValue>, rgb: [u8; 3], neutral: bool) -> bool {
    match tokens.get("danger.fill") {
        Some(TokenValue::Color { r, g, b, .. }) => {
            !access::danger_failures([*r, *g, *b], rgb).is_empty()
        }
        _ => !neutral && pack_roles::hue_reads_as_danger(rgb),
    }
}

/// Sets every role token [`COMPONENT_ROLES`] and [`accent`] find in `refs` that
/// neither the name table (`tokens` as read) nor an earlier reference set;
/// a referenced shift (a negative channel) sets nothing.
pub fn apply(
    refs: &[Ref],
    rows: &[ColourRow],
    tokens: &mut BTreeMap<String, TokenValue>,
) -> Vec<RefsApplied> {
    let named: Vec<String> = tokens.keys().cloned().collect();
    let mut out = Vec::new();
    let found = accent(refs, rows).into_iter().chain(
        refs.iter()
            .flat_map(|r| roles(r).map(move |t| (t, r, false))),
    );
    for (token, r, fallback) in found {
        let Some(row) = rows.iter().find(|c| c.name == r.colour) else {
            continue;
        };
        // The selection ground stands in only when the fill is still unset.
        if fallback && tokens.contains_key(token) {
            continue;
        }
        let kept = if named.iter().any(|n| n == token) {
            Some("its role-named colour wins")
        } else if tokens.contains_key(token) {
            Some("an earlier reference set it")
        } else if let Ok(rgb) = absolute(&row.name, "a referenced colour", row.value) {
            if token == "accent.fill" && reads_as_danger(tokens, rgb, !has_hue(row)) {
                out.push(RefsApplied {
                    reference: r.clone(),
                    token,
                    kept: Some("D1-D3: this hue as a fill would read as danger"),
                });
                continue;
            }
            tokens.insert(token.to_owned(), walk::color(rgb));
            None
        } else {
            Some("a signed image shift, not a colour")
        };
        out.push(RefsApplied {
            reference: r.clone(),
            token,
            kept,
        });
    }
    out
}
