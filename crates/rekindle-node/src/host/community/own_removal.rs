//! The local membership removal retained for read-only history.

/// We were removed from a community: kicked (`MemberRemoved`) or banned
/// (`BanEntry`), and by whom (plan E3.2 S9 own removal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnRemoval {
    pub banned: bool,
    /// The removal's author, when the merge names one (the creator's
    /// departure has none).
    pub by: Option<rekindle_types::id::PseudonymKey>,
    /// The remover's display name as we knew it when the removal was first
    /// merged (A/B R5-2): its verified card or its profile then, kept with
    /// the removal (`communities.removed_by_name`) so the teardown and a
    /// restart do not lose it. The merge does not set it.
    pub by_name: Option<String>,
    /// The reason the removal op gave (A/B R5-2).
    pub reason: Option<String>,
}

impl OwnRemoval {
    /// Our removal in `governance`, if `me` (our pseudonym, hex) departed
    /// by a removal: a `MemberLeft` of ours is a leave, not a removal.
    #[must_use]
    pub fn of(governance: &rekindle_governance::state::GovernanceState, me: &str) -> Option<Self> {
        let me = hex::decode(me)
            .ok()
            .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
            .map(rekindle_types::id::PseudonymKey)?;
        let banned = governance.bans.contains(&me);
        let removed = governance.is_departed(&me) && governance.removed.contains_key(&me);
        (banned || removed).then(|| Self {
            banned,
            by: governance.removed_by.get(&me).cloned(),
            by_name: None,
            reason: governance.removal_reasons.get(&me).cloned(),
        })
    }
}
