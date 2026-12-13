//! Serde field adapter for bus values with a public JSON shape that requires
//! a self-describing decoder or omits fields. Apply it at the field carrying
//! that value. Human-readable serializers see the original typed value;
//! postcard sees one length-prefixed JSON byte string. Tagged enums, flattened
//! maps and omitted fields are then interpreted by Serde's JSON decoder.
//! The surrounding bus envelope stays positional.

use serde::de::{DeserializeOwned, Error as _};
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub fn serialize<T: Serialize, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    if serializer.is_human_readable() {
        value.serialize(serializer)
    } else {
        let json = serde_json::to_vec(value).map_err(S::Error::custom)?;
        serializer.serialize_bytes(&json)
    }
}

pub fn deserialize<'de, T: DeserializeOwned, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<T, D::Error> {
    if deserializer.is_human_readable() {
        T::deserialize(deserializer)
    } else {
        let json = <&[u8]>::deserialize(deserializer)?;
        serde_json::from_slice(json).map_err(D::Error::custom)
    }
}
