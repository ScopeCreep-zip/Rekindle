//! Clearance tiers — sensitivity classification on Peers and Frames.

/// A byte that names no clearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownClearance(pub u8);

wire_enum! {
    /// Ordered sensitivity tiers, declared lowest first: a higher value is
    /// a higher clearance, and the order of the tiers is their order here.
    #[derive(PartialOrd, Ord)]
    Clearance: UnknownClearance {
        Unclassified = 0x00,
        Public       = 0x01,
        Internal     = 0x02,
        Confidential = 0x03,
        Restricted   = 0x04,
        Secret       = 0x05,
        TopSecret    = 0x06,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tiers_order_as_their_bytes_do_and_no_other_byte_is_one() {
        assert!(Clearance::ALL.is_sorted_by(|lower, higher| lower < higher && (*lower as u8) < (*higher as u8)));
        for tier in Clearance::ALL {
            assert_eq!(Clearance::try_from(*tier as u8), Ok(*tier));
        }
        assert_eq!(Clearance::try_from(0x07), Err(UnknownClearance(0x07)));
    }
}
