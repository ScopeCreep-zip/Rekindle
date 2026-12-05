//! Whose turn it is for something a process has a fixed number of: its
//! bulk buffers, its bulk workers.
//!
//! Every session carries one [`Class`] of traffic, named by whoever
//! admitted it. When more is asked for than there is, the class decides
//! the order ([`Ledger::next`]):
//!
//! - [`Class::Realtime`] is served before every other class, always:
//!   traffic with a deadline, for which late is useless;
//! - the other classes share what is left in proportion to their weights,
//!   by stride: each has a pass that advances by the inverse of its weight
//!   every time it is served, and the class with the lowest pass is next.
//!   No class with something waiting is passed over indefinitely, and the
//!   shares are exact, not on average;
//! - a class that had nothing waiting earns no credit for the time: it
//!   rejoins at the present pass, not at where it left off.
//!
//! Being served first is of no use when every unit is held, and held for
//! long. So a [`Policy`] also bounds what each class may hold
//! ([`Bound`]): units reserved to it, which no other class ever holds,
//! and a limit it never exceeds. A class waits while it holds its limit,
//! or while the units no class has reserved are all held, though units
//! reserved to others are free.

use std::num::{NonZeroU32, NonZeroUsize};

/// What kind of traffic a session carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Class {
    /// Traffic with a deadline: live media, anything late is useless to.
    /// Served before every other class.
    Realtime,
    /// Traffic someone is waiting on: requests, control, consensus.
    #[default]
    Interactive,
    /// Traffic measured by throughput: objects, blobs, replication.
    Bulk,
    /// Traffic that may take whatever is left: maintenance, backfill.
    Background,
}

impl Class {
    /// Every class, in the order ties are broken in.
    pub const ALL: [Self; 4] = [Self::Realtime, Self::Interactive, Self::Bulk, Self::Background];

    /// The class's place in [`Self::ALL`], and in every per-class array.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Realtime => 0,
            Self::Interactive => 1,
            Self::Bulk => 2,
            Self::Background => 3,
        }
    }
}

/// How many units a class may hold at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Bound {
    /// Units only this class holds, whatever the others ask for.
    pub reserved: usize,
    /// The most it holds; `None` for as many as there are.
    pub limit: Option<NonZeroUsize>,
}

/// What a class below [`Class::Realtime`] is given: its bound, and its
/// weight among the three of them. Of what is granted while all three
/// wait, each receives its weight over the sum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Share {
    pub bound: Bound,
    pub weight: NonZeroU32,
}

impl Share {
    /// A share of `weight` with nothing reserved and no limit.
    ///
    /// # Panics
    ///
    /// When `weight` is zero.
    #[must_use]
    pub const fn of_weight(weight: u32) -> Self {
        let Some(weight) = NonZeroU32::new(weight) else { panic!("a class's weight is not zero") };
        Self { bound: Bound { reserved: 0, limit: None }, weight }
    }
}

/// How a fixed number of units is divided among the classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub realtime: Bound,
    pub interactive: Share,
    pub bulk: Share,
    pub background: Share,
}

impl Default for Policy {
    /// Nothing reserved, no limit, weights 8 : 4 : 1.
    fn default() -> Self {
        Self {
            realtime: Bound::default(),
            interactive: Share::of_weight(8),
            bulk: Share::of_weight(4),
            background: Share::of_weight(1),
        }
    }
}

/// Why a [`Policy`] cannot divide a number of units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyError {
    /// The classes' reservations leave no unit that any class may hold:
    /// a class with none reserved could never be served.
    NothingShared { units: usize, reserved: usize },
    /// A class's limit is below what is reserved to it.
    LimitBelowReserve { class: Class, limit: usize, reserved: usize },
}

impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NothingShared { units, reserved } => {
                write!(f, "{reserved} of {units} units are reserved: none is left that every class may hold")
            }
            Self::LimitBelowReserve { class, limit, reserved } => {
                write!(f, "{class:?} is limited to {limit} units and has {reserved} reserved")
            }
        }
    }
}

impl std::error::Error for PolicyError {}

/// The pass one grant costs a class of weight one; a class of weight `w`
/// advances by this over `w`.
const STRIDE_ONE: u128 = 1 << 32;

impl Policy {
    /// The bound of `class`.
    #[must_use]
    pub const fn bound(&self, class: Class) -> Bound {
        match class {
            Class::Realtime => self.realtime,
            Class::Interactive => self.interactive.bound,
            Class::Bulk => self.bulk.bound,
            Class::Background => self.background.bound,
        }
    }

    /// How far `class`'s pass advances each time it is served; `None` for
    /// the class served first always, which has no pass.
    fn stride(&self, class: Class) -> Option<u128> {
        let weight = match class {
            Class::Realtime => return None,
            Class::Interactive => self.interactive.weight,
            Class::Bulk => self.bulk.weight,
            Class::Background => self.background.weight,
        };
        Some(STRIDE_ONE / u128::from(weight.get()))
    }

    /// The units of `units` no class has reserved.
    ///
    /// # Errors
    ///
    /// When this policy cannot divide `units` ([`PolicyError`]).
    pub fn shared_of(&self, units: usize) -> Result<usize, PolicyError> {
        let mut reserved = 0usize;
        for class in Class::ALL {
            let bound = self.bound(class);
            if let Some(limit) = bound.limit.filter(|limit| limit.get() < bound.reserved) {
                return Err(PolicyError::LimitBelowReserve { class, limit: limit.get(), reserved: bound.reserved });
            }
            reserved = reserved.saturating_add(bound.reserved);
        }
        match units.checked_sub(reserved) {
            Some(shared) if shared > 0 => Ok(shared),
            _ => Err(PolicyError::NothingShared { units, reserved }),
        }
    }
}

/// Who holds how many of a fixed number of units, and whose turn is next.
///
/// Invariants: a class holds no more than its limit; the units held
/// beyond the classes' reservations number no more than the units no
/// class reserved.
#[derive(Debug)]
pub(crate) struct Ledger {
    policy: Policy,
    /// The units no class has reserved.
    shared: usize,
    held: [usize; Class::ALL.len()],
    /// Per class, its pass (unused for the class served first always).
    pass: [u128; Class::ALL.len()],
    /// The pass of the class served last: where a class with nothing
    /// waiting rejoins.
    now: u128,
}

impl Ledger {
    /// A ledger of `units` units, none held.
    ///
    /// # Errors
    ///
    /// When `policy` cannot divide `units`.
    pub fn new(units: usize, policy: Policy) -> Result<Self, PolicyError> {
        let shared = policy.shared_of(units)?;
        Ok(Self { policy, shared, held: [0; Class::ALL.len()], pass: [0; Class::ALL.len()], now: 0 })
    }

    pub const fn policy(&self) -> Policy {
        self.policy
    }

    /// The units each class holds, in [`Class::ALL`] order.
    pub const fn held(&self) -> [usize; Class::ALL.len()] {
        self.held
    }

    /// The units held beyond what their classes have reserved.
    fn shared_in_use(&self) -> usize {
        Class::ALL.into_iter().map(|class| self.held[class.index()].saturating_sub(self.policy.bound(class).reserved)).sum()
    }

    /// Whether `class` may hold one more unit.
    pub fn may_take(&self, class: Class) -> bool {
        let bound = self.policy.bound(class);
        let held = self.held[class.index()];
        bound.limit.is_none_or(|limit| held < limit.get()) && (held < bound.reserved || self.shared_in_use() < self.shared)
    }

    /// `class` holds one more unit.
    pub fn took(&mut self, class: Class) {
        self.held[class.index()] += 1;
    }

    /// `class` holds one unit fewer.
    pub fn gave_back(&mut self, class: Class) {
        self.held[class.index()] -= 1;
    }

    /// `class`, which had nothing waiting, has: it earns no credit for
    /// the time.
    pub fn rejoined(&mut self, class: Class) {
        let pass = &mut self.pass[class.index()];
        *pass = (*pass).max(self.now);
    }

    /// The class whose turn it is among those `waits` says have something
    /// waiting and that may hold one more unit, now counted as holding
    /// it: the class served first always, if it is one of them; else the
    /// one with the lowest pass, which then advances.
    pub fn next(&mut self, waits: impl Fn(Class) -> bool) -> Option<Class> {
        let served = |ledger: &Self, class: Class| waits(class) && ledger.may_take(class);
        let class = if served(self, Class::Realtime) {
            Class::Realtime
        } else {
            let (class, stride) = Class::ALL
                .into_iter()
                .filter(|class| served(self, *class))
                .filter_map(|class| Some((class, self.policy.stride(class)?)))
                .min_by_key(|(class, _)| self.pass[class.index()])?;
            self.now = self.pass[class.index()];
            self.pass[class.index()] += stride;
            class
        };
        self.took(class);
        Some(class)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: fn(Class) -> bool = |_| true;

    fn limit(units: usize) -> Option<NonZeroUsize> {
        NonZeroUsize::new(units)
    }

    /// The classes served by `grants` turns of one unit passed from each
    /// to the next, every class waiting throughout.
    fn served(ledger: &mut Ledger, grants: usize) -> Vec<Class> {
        (0..grants)
            .map(|_| {
                let class = ledger.next(|class| class != Class::Realtime).expect("a weighted class is served");
                ledger.gave_back(class);
                class
            })
            .collect()
    }

    fn count(served: &[Class], class: Class) -> usize {
        served.iter().filter(|served| **served == class).count()
    }

    #[test]
    fn the_weighted_classes_share_eight_to_four_to_one_exactly() {
        let mut ledger = Ledger::new(1, Policy::default()).unwrap();
        let served = served(&mut ledger, 26);
        let shares = |served: &[Class]| [Class::Interactive, Class::Bulk, Class::Background].map(|class| count(served, class));
        assert_eq!(shares(&served), [16, 8, 2]);
        assert_eq!(shares(&served[..13]), [8, 4, 1], "in the first thirteen, not only over the whole run");
    }

    #[test]
    fn the_weights_are_the_policys() {
        let policy = Policy { interactive: Share::of_weight(1), bulk: Share::of_weight(3), ..Policy::default() };
        let mut ledger = Ledger::new(1, policy).unwrap();
        let served = served(&mut ledger, 10);
        assert_eq!([Class::Interactive, Class::Bulk, Class::Background].map(|class| count(&served, class)), [2, 6, 2]);
    }

    #[test]
    fn traffic_with_a_deadline_is_served_first_while_it_waits() {
        let mut ledger = Ledger::new(1, Policy::default()).unwrap();
        for _ in 0..3 {
            assert_eq!(ledger.next(EVERY), Some(Class::Realtime));
            ledger.gave_back(Class::Realtime);
        }
        assert_eq!(ledger.next(|class| class != Class::Realtime), Some(Class::Interactive));
    }

    #[test]
    fn a_class_earns_no_credit_while_it_has_nothing_waiting() {
        let mut ledger = Ledger::new(1, Policy::default()).unwrap();
        for _ in 0..16 {
            assert_eq!(ledger.next(|class| class == Class::Interactive), Some(Class::Interactive));
            ledger.gave_back(Class::Interactive);
        }
        ledger.rejoined(Class::Bulk);
        let both = |class| matches!(class, Class::Interactive | Class::Bulk);
        let served: Vec<Class> = (0..6)
            .map(|_| {
                let class = ledger.next(both).unwrap();
                ledger.gave_back(class);
                class
            })
            .collect();
        assert_eq!(count(&served, Class::Bulk), 2, "its share from now on, one in three: {served:?}");
    }

    #[test]
    fn units_reserved_to_a_class_are_held_by_no_other() {
        let policy = Policy { realtime: Bound { reserved: 1, limit: None }, ..Policy::default() };
        let mut ledger = Ledger::new(3, policy).unwrap();
        let others = |class| class != Class::Realtime;
        assert!(ledger.next(others).is_some());
        assert!(ledger.next(others).is_some());
        assert_eq!(ledger.next(others), None, "the third unit is reserved");
        assert_eq!(ledger.next(EVERY), Some(Class::Realtime));
        assert_eq!(ledger.next(EVERY), None, "every unit is held");
    }

    #[test]
    fn a_class_with_units_reserved_may_also_hold_shared_ones() {
        let policy = Policy { realtime: Bound { reserved: 1, limit: None }, ..Policy::default() };
        let mut ledger = Ledger::new(2, policy).unwrap();
        assert_eq!(ledger.next(EVERY), Some(Class::Realtime));
        assert_eq!(ledger.next(EVERY), Some(Class::Realtime));
        assert!(!ledger.may_take(Class::Interactive));
    }

    #[test]
    fn a_class_never_holds_more_than_its_limit() {
        let bulk = Share { bound: Bound { reserved: 0, limit: limit(1) }, ..Share::of_weight(4) };
        let mut ledger = Ledger::new(4, Policy { bulk, ..Policy::default() }).unwrap();
        let only_bulk = |class| class == Class::Bulk;
        assert_eq!(ledger.next(only_bulk), Some(Class::Bulk));
        assert_eq!(ledger.next(only_bulk), None, "though three units are free");
        ledger.gave_back(Class::Bulk);
        assert_eq!(ledger.next(only_bulk), Some(Class::Bulk));
    }

    #[test]
    fn a_policy_that_cannot_divide_the_units_is_refused() {
        let all_reserved = Policy { realtime: Bound { reserved: 2, limit: None }, ..Policy::default() };
        assert_eq!(Ledger::new(2, all_reserved).unwrap_err(), PolicyError::NothingShared { units: 2, reserved: 2 });
        let below = Policy { realtime: Bound { reserved: 2, limit: limit(1) }, ..Policy::default() };
        assert_eq!(
            Ledger::new(8, below).unwrap_err(),
            PolicyError::LimitBelowReserve { class: Class::Realtime, limit: 1, reserved: 2 },
        );
    }
}
