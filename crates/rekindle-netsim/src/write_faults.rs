//! The write selectors of [`crate::Fault::WriteFails`],
//! [`crate::Fault::WritePartial`] and [`crate::Fault::WriteStalls`], and
//! how the sim matches a set against them; split from `faults.rs`.

use rekindle_records::port::RecordSchema;

use crate::network::{Faults, NetRecord};

/// Which of a node's sets [`Fault::WriteFails`] or [`Fault::WritePartial`]
/// refuses: the network refusing that writer's sets, chosen by what they
/// write.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Writes {
    /// Every set of this record.
    Record(String),
    /// Every set of this subkey in the records `record` selects (any
    /// record when `None`): a record the node creates mid-scenario (a
    /// joiner's member record) is covered before its key is known.
    Subkey {
        subkey: u32,
        record: Option<Records>,
    },
}

/// Which records a [`Writes::Subkey`] covers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Records {
    /// This record only.
    Key(String),
    /// The records the writing node created with this many owner subkeys
    /// and no members (`DFLT(n)`): a joiner's own member record is
    /// `DFLT(8)`, and the channel, presence and other records it writes
    /// are not.
    CreatedDflt(u16),
}

impl Writes {
    pub(crate) fn selects(
        &self,
        node: usize,
        key: &str,
        subkey: u32,
        record: Option<&NetRecord>,
    ) -> bool {
        match self {
            Self::Record(selected) => selected == key,
            Self::Subkey {
                subkey: selected,
                record: of,
            } => {
                *selected == subkey
                    && match of {
                        None => true,
                        Some(Records::Key(selected)) => selected == key,
                        Some(Records::CreatedDflt(subkeys)) => record.is_some_and(|r| {
                            r.creator == node
                                && r.schema
                                    == (RecordSchema::Dflt {
                                        owner_subkeys: *subkeys,
                                    })
                        }),
                    }
            }
        }
    }
}

impl Faults {
    /// How many replicas take `node`'s set of `key`/`subkey`: `None` when
    /// no write fault selects it, else the fewest any selecting fault
    /// allows (`0` for [`Fault::WriteFails`]).
    pub(crate) fn accepting(
        &self,
        node: usize,
        key: &str,
        subkey: u32,
        record: Option<&NetRecord>,
    ) -> Option<usize> {
        self.write_limits
            .iter()
            .filter(|((n, of), _)| *n == node && of.selects(node, key, subkey, record))
            .map(|(_, accepting)| *accepting)
            .min()
    }
}
